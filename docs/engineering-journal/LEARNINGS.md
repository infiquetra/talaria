# Learnings - talaria

> Empirical findings, mechanisms, fixes, validations, and generalizable rules. Keep newest entries first.

## 2026-12-16 — A shortened Write diff can hide an overwrite

**Evidence.** The [Write preview tests](../../crates/talaria-tui/tests/integration/tool_cells.rs)
include an addition-only prefix whose hunk header declares two old lines. They also
cover a new file with a missing final newline and a single character carrying
100,000 combining marks.

**Mechanism.** The gateway can stop before the first removed or unchanged row.
The [tool renderer](../../crates/talaria-tui/src/tool_cell.rs) checks the old range
of a partial hunk and treats newline notes as metadata. It bounds the source bytes
before splitting graphemes, then uses the wrapped rows to limit syntax work.

**Generalizable rule.** Check the metadata before interpreting a truncated prefix,
and bound the input to each expensive display operation.

## 2026-12-16 — Preview tests can hide a missing grammar loader

**Evidence.** The [terminal startup test](../../crates/talaria-tui/tests/terminal_warm_up.rs)
observed zero grammar loads after opening a terminal, even though the Write preview
tests showed syntax colours.

**Mechanism.** The preview fixtures warmed the process-wide grammar cache themselves.
The [terminal constructor](../../crates/talaria-tui/src/terminal.rs) now starts the
background loader after setup succeeds. Opening a second terminal reuses the loader.

**Generalizable rule.** Test startup in a fresh process when fixtures initialise shared state.

## 2026-12-16 — Tool rows read their colours separately from Markdown

**Evidence.** The [terminal regression test](../../crates/talaria-tui/tests/integration/theme_file_surfaces.rs)
observed the terminal's default foreground on `Shell` with a Dracula skin. Without a
background reply, the list and transcript also inherited the terminal's colours.

**Mechanism.** Markdown reads the resolved catalogue. Tool rows read `ToolTheme`,
which previously received catalogue styles only when a file report was requested.
The [resolver](../../crates/talaria-tui/src/theme/file.rs) now layers the skin into
the palette before resolving individual styles. It binds tool styles even in automatic
mode and removes their backgrounds before writing to native scrollback.

**Generalizable rule.** Test each renderer's emitted colours with a distinctive terminal
default, including a run without a background reply.

## 2026-12-13 — Long help lists only part of the command surface

**Evidence.** The commands section of `talaria --help` lists `config check`,
`setup`, `update` and `flight`. The [dispatcher](../../crates/talaria-cli/src/main.rs)
also routes commands such as `profiles`, `doctor` and `workflow`. The
[documentation tests](../../crates/talaria-cli/tests/docs.rs) exercise
missing rows, missing test names and numbers from a different test.

**Mechanism.** Several commands parse their own arguments before the main
parser runs. A check based only on the main help would allow their rows to
disappear. The table check adds those commands and the three output modes
to the groups read from help. It looks for each number inside the linked
test body so another test in the same file cannot supply it.

**Generalizable rule.** Compare help with dispatch before using it as the
inventory for a command reference.

## 2026-12-13 — A fleet shortcut depends on what the terminal sends

**Evidence.** We tested Meta+L in an 80×24 Linux terminal running tmux 3.4
against the [local test gateway](../../crates/talaria-app/tests/support/mock_gateway.rs).
On macOS 27.2.1 we used tmux 3.7c, GNU Screen 4.00.03 and a direct
pseudoterminal with tui-test 0.1.1. In all four cases the shortcut opened
the fleet with both an empty composer and an unsent draft. Esc restored
the original contents exactly. Sending the composed character `¬` inserted
it without opening the fleet. The macOS tests exercised terminal input
directly and did not test physical Option key settings in desktop apps.
The [key map tests](../../crates/talaria-tui/src/keys.rs) also exercise the
same shortcut in the model picker without a conflict.

**Mechanism.** The composer receives either a letter with a modifier or a
composed character. Only the former matches the fleet shortcut. The model
picker resolves its effort keys in a separate context.

**Generalizable rule.** Check a new shortcut through the terminal with a
draft present and verify the draft again after closing the overlay.

## 2026-12-13 — Keep tool receipt paths separate from replay matching

**Evidence.** [Replay matching](../../crates/talaria-app/src/rebuild.rs) compares the
subjects of live and stored tool calls. The [receipt tests](../../crates/talaria-core/tests/integration/tool_view.rs)
cover a folder change during a call, a restored row and a path long enough to lose its middle.

**Mechanism.** A snapshot knows the current folder but cannot identify the folder of an
earlier call. The reducer copies the folder only when a call starts. A compact receipt
shortens the original path argument against that copy before fitting it to the available
columns. The subject used to match the same call on reconnect stays independent of the folder.

**Generalizable rule.** Capture display context when an event happens and keep it out of replay identity.

## 2026-12-13 — A branch can show two cells and commit the whole snapshot

**Evidence.** The [branch test](../../crates/talaria-app/tests/integration/mutate_wire.rs)
opens a child with four display cells and a receipt for nine copied messages.
The [rewind tests](../../crates/talaria-app/tests/integration/rewind_service.rs)
check the child’s last prompt and reply, both commit cursors, and the 50-cell
replay on an ordinary switch. Resuming an untitled session after an untitled
branch used to show the branch’s first prompt in the new session’s separator.

**Mechanism.** The [session installer](../../crates/talaria-app/src/app.rs)
used to print the resume separator and history before announcing the branch.
Native scrollback cannot take those lines back. The installer now chooses the
branch block first. The receipt supplies the message count, while the child
snapshot supplies the context and the end of the final cells. The workspace
retains the skipped cells in order. Both cursors advance past them so the next
event cannot print them again. The child’s fallback title expires when Talaria
leaves the session, so the next snapshot supplies its own title.

**Generalizable rule.** Decide what to print before writing to scrollback.
Track progress through the source independently of how much context is shown.

## 2026-12-13 — A flight report needs the same gateway choice as doctor

**Evidence.** The [flight command tests](../../crates/talaria-cli/tests/flight_cli.rs)
count connections at three local homes. Only the selected home received an
identity request. A configured default remote received none, and the report
contained no remote name or address. The confirmation test changes settings
after the preview and compares the saved bytes with a scripted export.

**Mechanism.** Flight inspection returns before normal startup installs the
configured Hermes home. The [report command](../../crates/talaria-cli/src/flight_report.rs)
uses doctor's target choice and installs the local home before probing. It
previews the compressed bytes and keeps them through confirmation. Reading
settings again at that point could change what the user agreed to share.

**Generalizable rule.** Resolve the diagnostic target once and write exactly the bytes the user reviewed.

## 2026-12-13 — Reopening the same approval starts a new period of input

**Evidence.** In the [terminal tests](../../crates/talaria-cli/src/run.rs),
binding the fleet answer action to 1, pressing Esc and holding 1 to reopen the
same approval sent an answer. The first ignored press also changed a hint
without asking the application to draw it.

**Mechanism.** The terminal remembered the last displayed card after it lost
focus. On re-entry the matching identity hid the change of focus. Clearing the
displayed card while retaining the last unreleased key makes the opening press
ineligible to answer. Showing and clearing the hint both request a redraw.

**Generalizable rule.** Treat each return to an approval as a new opportunity for consent, even when the request is unchanged.

## 2026-12-13 — A fleet row can have several open requests

**Evidence.** The [two-session tests](../../crates/talaria-app/tests/integration/fleet_view_flow.rs)
count responses on each gateway connection. With two approvals in one session,
the worker could answer the other open prompt when given its valid key.
The [queue tests](../../crates/talaria-core/tests/integration/fleet_view_keys.rs)
also exercise requests that gain or lose a generation as the peek changes.

**Mechanism.** A row status reports whether any prompt is open. Triage tracks
the profile, session and request slot. Prompts require an execution generation.
Live masked requests have a responder instance, and external permissions have
a responder and a tool call. Neither has a prompt generation. Each new request
waits for its own peek, and both keyboard and voice answers are checked again
at dispatch. A placeholder keeps its place in the queue as its details arrive.
That order lets a skip survive the change, but cannot authorize a response.

**Generalizable rule.** Bind a response to the exact request shown and verify that identity again before sending.

## 2026-12-13 — Retrying Stop depends on which field Hermes refused

**Evidence.** The [queue service tests](../../crates/talaria-app/tests/integration/queue_service.rs)
record both interrupt requests when the mock gateway rejects `hold_queue`.
The [session flow tests](../../crates/talaria-app/tests/integration/session_flow.rs)
check that both requests target the same turn and that `/stop` sends `process.stop` once.

**Mechanism.** The [session service](../../crates/talaria-app/src/sessions.rs)
normally reduces gateway errors to a reason. Two refusals can both say
`invalid_params` even though one names the optional hold and the other names
the turn generation. The service checks the field list before that detail is
lost. Only a refusal naming the requested hold permits one plain interrupt.
A lost reply leaves the outcome unknown. The app remembers the refusal and
shows the note once for that profile and session.

**Generalizable rule.** Check the structured refusal before retrying an operation with fewer parameters.

## 2026-12-12 — An empty tool list cannot prove a turn was safe to repeat

**Evidence.** The [failure card tests](../../crates/talaria-core/tests/integration/failure_card.rs)
exercise a session opened mid-turn, a tool completion without a start, and a turn
that outlives the limit on settled prompt cells. The [queue flow](../../crates/talaria-core/src/queue/flow.rs)
can also keep an entry for the current prompt until its receipt arrives.

**Mechanism.** A snapshot may contain no evidence of earlier tools, and a message
delta can mark a turn as running without a start event. The reducer tracks the
start and counts tool events independently of transcript rows. At failure it
remembers whether another prompt was waiting. The card checks the queue again
before acting, excluding the current prompt's already drawn entry.

**Generalizable rule.** Require positive evidence for a repeated action and recheck it when the user acts.

## 2026-12-12 — Separate model readiness from gateway health

**Evidence.** The [doctor service tests](../../crates/talaria-app/tests/integration/doctor_service.rs)
exercise a healthy gateway that reports missing credentials, denies the check or
leaves it unanswered. The [command tests](../../crates/talaria-cli/tests/integration/doctor_cli.rs)
show that a failed model check exits 1 while a server warning alone exits 0.

**Mechanism.** A successful handshake establishes access to a profile. The model
route can still lack credentials. The [doctor](../../crates/talaria-app/src/doctor.rs)
keeps that connection open for two concurrent read-only calls. An explicit negative
model result establishes failure. A missing method, denial or timeout leaves the
answer unknown. The settings and recording rows come from a single local read
before gateway discovery, so they remain available offline.

**Generalizable rule.** Keep an explicit failure separate from an unavailable check.

## 2026-12-12 — Reading a saved approval list back cannot reveal an overwritten addition

**Evidence.** The dashboard tests in `crates/talaria-app/tests/integration/permissions_service.rs`
cover an edit before confirmation, an addition between the comparison and the write, and an
edit after the write. The settings tests in `crates/talaria-app/tests/integration/settings_service.rs`
check the profile ticket and the complete request body.

**Mechanism.** The dashboard ticket selects the profile. A review keeps its own profile client
even if the settings screen loads a different profile. The final comparison catches earlier
changes, but the write replaces the whole allowed list. An addition made in the gap can
disappear before the next read. A matching result proves only what the gateway returned
at that moment. Even a retry with a new ticket after an authentication refusal would reuse
the old comparison.

**Generalizable rule.** Bind the review to its destination, compare again before replacing
a list, and require a new review for each write. Report only what the reply and next read show.

## 2026-12-12 — The session list must use the capabilities of the connection that sends it

**Evidence.** The session picker tests in `crates/talaria-app/tests/integration/directory_wire.rs` exercise all four capability combinations on both host and profile connections. The screen test `picker_search_reaches_the_next_stored_list` in `crates/talaria-app/tests/integration/session_flow.rs` advertises search only after the foreground connection opens. The generated list parameters in `crates/hermes-contract/src/generated/schemas.rs:2667` serialize the picker flag even when it is false.

**Mechanism.** The picker negotiates its own connection and may fall back to a single profile. Its handshake tells Talaria independently whether to request richer rows and whether to search stored sessions. Building the parameters in `DirectoryService::start_lists` lets Talaria omit unsupported keys entirely. Only the stored list for the profile that returned a cursor can use it, and a filter change invalidates that cursor.

**Generalizable rule.** Check each optional parameter against the connection and operation that will carry it. Test the complete request so an unwanted key cannot pass unnoticed.

## 2026-12-12 — A paste can still suppress Enter after the text appears

**Evidence.** The [composer tests](../../crates/talaria-tui/tests/integration/composer_paste.rs)
exercise Enter before and after the buffer flushes. They also check that the
notice survives redraws, a key release and a timer tick. The
[terminal loop tests](../../crates/talaria-cli/src/run.rs)
check that neither steer nor send now fires during collection or at 119 milliseconds,
and that both work at 120 milliseconds.

**Mechanism.** The [paste detector](../../crates/talaria-tui/src/composer/paste_burst.rs)
flushes text after 8 milliseconds of quiet. Its Enter window stays open for 120
milliseconds after the last burst event. Flushing on a shortcut used to close
that window before checking it. The composer now checks for buffered text first,
then uses the detector's Enter decision. It reports a suppressed submit once the
line break is visible. Clearing the notice on the first draw let the next
redraw erase it immediately. The next key press after the burst or a new
paste now clears it.

**Generalizable rule.** Check whether a paste still owns the input before a
shortcut flushes or sends the draft.

## 2026-12-12 — Measure the rows that the terminal will draw

**Evidence.** In the [slash palette test](../../crates/talaria-tui/tests/integration/palette_render.rs),
an offscreen command moved the description of `/quit` from column 10 to column 33
in a 60-column pane. The [model picker test](../../crates/talaria-tui/tests/integration/model_picker_render.rs)
shows 13 models at 80 by 24 with two lines of details, up from nine.

**Mechanism.** The palette now measures only visible command names. The
[picker layout](../../crates/talaria-tui/src/picker_frame/mod.rs) counts the wrapped
banner, heading and details for the current selection. A short list leaves its
unused scroll indicator row for the heading. Drawing, mouse selection and page
movement all use that layout.

**Generalizable rule.** Measure visible content after wrapping and share the resulting dimensions with input handling.

## 2026-12-12 — Check package identities when sharing release dependencies

**Evidence.** Comparing the sorted name, version and source of every entry in
[`Cargo.lock`](../../Cargo.lock) before and after the updater gave the same
453 entries. Only ten dependency lines appeared under `talaria-cli`. The
[dependency test](../../crates/talaria-cli/tests/integration/update_cmd.rs)
checks the network stack, the two existing `sha2` versions and excluded clients
and providers.

**Mechanism.** The lock file already listed `flate2` and `http` for tests.
Moving those dependencies into the regular build is visible only in the
[manifest](../../crates/talaria-cli/Cargo.toml). Keeping default features off
when inheriting `rustls` and `tokio-rustls` keeps the build on ring alone.

**Generalizable rule.** Compare package identities and inspect dependency
sections and features separately when promoting test dependencies.

## 2026-12-12 — Distinguish release requests from local listener probes

**Evidence.** The [update test server](../../crates/talaria-cli/tests/integration/update_cmd.rs)
received a cleartext request for `/` even in a control run with no updater
process. The release client requests only the release paths and asset locations.

**Mechanism.** Checking just the first byte counted every local web probe as a
download. The fixture now ignores unrelated root probes. A cleartext request
to any other path, one identifying Talaria, or one carrying credentials still
fails the test.

**Generalizable rule.** Run the listener alone as a control before attributing
every incoming connection to the client under test.

## 2026-12-12 — Check user references before expanding uploaded file labels

**Evidence.** The live file drop produced a label for a plain text file, then
submission refused it as a credential. The [attachment tests](../../crates/talaria-app/tests/integration/attachments_service.rs)
reproduce the refusal for immediate and held prompts and check that typing or
pasting the same storage path is still refused.

**Mechanism.** Hermes can store a successful upload inside its protected home.
Only an accepted upload creates a file chip in the [attachment handler](../../crates/talaria-app/src/attachments.rs).
Checking the final request treated that chip's reference as user input.
The handler now checks the visible draft and the text with paste labels expanded
before substituting uploaded references. A held prompt keeps that user text so
the [session open handler](../../crates/talaria-app/src/app.rs) can repeat both
checks with the gateway's workspace and home.

**Generalizable rule.** Keep the origin of each reference available until the
last permission check. A storage directory alone cannot establish who supplied a path.

## 2026-12-12 — Prove interruption across streaming frames

**Evidence.** The live count reached 2,000 after a single Escape. With the same prompt,
two taps stopped the count early and the session answered a fresh prompt. The
[smoke check](../../tools/smoke/src/steps.rs) verifies progress before the taps and
checks that output settles afterward.

**Mechanism.** The [terminal client](../../crates/talaria-cli/src/run.rs) caps the live
tail at 15 rows. The [scrollback notice](../../crates/talaria-tui/src/live.rs) takes one
of those rows when the tail is clipped. Counting distinct numbers across frames lets
the harness observe 15 values while the reply is still streaming. The
[interrupt key](../../docs/keybindings.md) requires a second press within two seconds.

**Generalizable rule.** Measure progress across frames and exercise the same confirmation
sequence a user needs to stop an active turn.

## 2026-12-12 — Reading approval focus must preserve the last rendered frame

**Evidence.** The [seat file resize test](../../crates/talaria-app/tests/herdr_seat_sidecar.rs)
checks that a skipped approval draw withdraws shortcuts and that a visible redraw restores
both the published shortcuts and local confirmation.

**Mechanism.** [`PromptStack::section`](../../crates/talaria-tui/src/prompts/stack.rs)
blocks confirmation until the renderer shows the required choices. Calling it to check for
a card after drawing would block confirmation again. The [terminal input path](../../crates/talaria-cli/src/run.rs)
uses `has_cards()` for that check. Seat reporting reads the same resize guard as local input.

**Generalizable rule.** Query focus without starting a new frame when keyboard actions depend
on what the user can see.

## 2026-12-11 — Keep the evidence when a workflow inherits an assignment result

**Evidence.** The diamond workflow test reuses a source and an independent review on
its first resume. A second resume starts at the join and needs both inherited results
and the review completed during the first resume.
[`workflow_subdag_resume.rs`](../../crates/talaria-cli/tests/workflow_subdag_resume.rs)

**Mechanism.** A reused assignment makes no agent call, so the new journal has no
completion line for it. The new run records its inherited input and output digests at
startup. The approved script includes the values that the new assignments receive.
[`journal/hivecode.rs`](../../crates/talaria-workflow/src/journal/hivecode.rs)

**Generalizable rule.** When skipping work on replay, carry the evidence needed to
verify that work on the next replay.

## 2026-12-11 — Wire local paste transforms in both Composer::handle_paste and run::paste_actions

**Evidence.** Adding `<hc from="...">...</hc>` bracketed-paste parsing only inside
[`Composer::handle_paste`](../../crates/talaria-tui/src/composer/mod.rs) makes TUI composer
integration tests pass, while the live terminal loop in
[`run.rs`](../../crates/talaria-cli/src/run.rs) routes `Event::Paste` through `paste_actions` ->
`UserAction::Paste` -> `AttachmentEffect::EditDraft` -> `Composer::replace_range`, bypassing
`Composer::handle_paste` completely. In addition, `TuiScreen::sync_title` calls
`composer.set_title(None)` whenever the draft is not in `!` shell mode, which would erase a
pasted sender badge stored directly in `Composer::title`.

**Mechanism.** Both `Composer::handle_paste` and `run::paste_actions` now call the pure
[`hc_envelope::parse_envelope`](../../crates/talaria-tui/src/composer/hc_envelope.rs) helper when
the draft is empty, applying the sanitized sender badge and per-draft literal-submit policy on
`Composer` while keeping `explicit_title` separate from `hc_sender` so `set_title(None)` preserves
the active sender badge until the draft is submitted, cleared, or emptied. Non-paste paths never
call `parse_envelope`.

**Generalizable rule.** Any behavior scoped to local terminal bracketed paste must be wired at
both `Composer::handle_paste` and `run::paste_actions`, and composer border decorations owned by
paste metadata must live separately from caller-controlled `set_title` state.

## 2026-12-11 — Resolve existing parents of missing local file mentions

**Evidence.** The [attachment regression test](../../crates/talaria-app/tests/integration/attachments_service.rs#L1444)
reproduced [the macOS failure](https://github.com/infiquetra/talaria/actions/runs/48916872520/job/150445937103)
on Linux by linking `var` to `private/var`. Talaria accepted a missing `shared/readme.md`
even though `~/.ssh` pointed to `shared`.

**Mechanism.** The credential directory resolved through the parent link. The missing file
prevented the full path from resolving, so the two paths had different prefixes. Local mentions
now resolve the longest existing prefix and append the missing components. Remote mentions
use only the path text.

**Generalizable rule.** When a local path may be missing, resolve its existing ancestors before
comparing it with a protected directory.

## 2026-12-11 — Check session ownership and remote paths again before sending

**Evidence.** The replay and side request tests in
[`app.rs`](../../crates/talaria-app/src/app.rs) deliver a reclaim before the application
sees it or before a scheduled task runs. The [Send Now tests](../../crates/talaria-app/tests/integration/session_reclaimed.rs#L896)
follow refused drafts across a profile change. The [remote attachment tests](../../crates/talaria-app/tests/integration/attachments_service.rs#L1807)
cover a home directly under the root and a pasted reference held through startup.

**Mechanism.** The link can learn that Hermes unloaded a session while an older replay gap is
still waiting in the application inbox. Automatic recovery and side requests check the shared
fence again when they run. Only a successful explicit resume can lift it. Send Now keeps the
original draft with its submission, profile and session so a refusal can return it even after
the queue changes. At startup the gateway can supply a home and workspace after the user types.
Talaria checks both the held draft and its expanded text against those paths before dispatch.

**Generalizable rule.** Keep the original input with its owner until settlement and recheck any
conditions that can change while work waits.

## 2026-12-11 — Keep `runtime.describe` after `client.hello` and disable local symlink resolution on remote `@file` checks

**Evidence.** Wiring Hermes v1.0.0 `client.hello` in
[`connect.rs`](../../crates/hermes-client/src/connect.rs) (`handshake_hello.rs`) and remote `@`
mention filtering in [`attachments.rs`](../../crates/talaria-app/src/attachments.rs)
(`attachments_service.rs::remote_mentions`).

**Mechanism.** Neither `GatewayReadyPayload` nor `SessionResumedResult` in Hermes v1.0.0 carries
authenticated `instance_id` or `profile_id`, so skipping `runtime.describe` after `client.hello`
would bypass `HandshakeError::IdentityChanged`. Keeping the two-call sequence (`client.hello` then
`runtime.describe`, or `client.hello` -> `-32601` -> `client.capabilities` -> `runtime.describe`)
negotiates v1.0.0 capabilities while keeping identity verification unconditional and last. On the
attachment side, `credential_path` and `under_directory` previously called `std::fs::canonicalize`
on both the candidate path and local credential stores (such as `~/.ssh`), so a local symlinked
store could misclassify a remote workspace path while remote lexical filtering was active; skipping
canonicalization in all four helper paths when `remote == true` keeps every lexical credential rule
intact without touching local symlinks.

**Generalizable rule.** Never drop `runtime.describe` unless the replacement frame carries
authenticated instance and profile identity, and when disabling local filesystem canonicalization
for remote paths, disable it on both the target path and the denylist directory roots.

## 2026-12-11 — Keep permission replies with the session and connection that requested them

**Evidence.** The reconnect test in [app.rs](../../crates/talaria-app/src/app.rs#L27153)
reproduced a command labelled “Approvals off (profile)” on a new connection before any fresh
reply. The [return test](../../crates/talaria-app/src/app.rs#L27240) caught a second bypass read.
The [refusal test](../../crates/talaria-core/tests/integration/permissions_command.rs#L296)
found that a rejected profile change left the profile waiting for a reply.

**Mechanism.** A session switch can see the new socket before the connection event arrives.
The first observation retires the old requests and cached readings. On the same socket, a
returning session keeps its pending bypass read and original request number. A refused profile
write replaces the profile read it displaced while the existing bypass read continues.

**Generalizable rule.** Invalidate readings when their connection changes. When only the visible
session changes, carry each outstanding request with its owner.

## 2026-12-11 — Keep client-derived tool provenance typed on `ToolCell`, unrecorded by flight, and scoped to `terminal`

**Evidence.** Cross-vendor review of `#840` (PR #924) caught seven bugs in the initial JSON-key-smuggling approach: `/permissions log` went through `CommitLines` (recording entries into flight `events.jsonl`), `tool.complete` read only string `result` payloads (dropping structured objects), omitted/plain-text/non-object results lost confirmed approvals-off receipts, non-terminal tools could supply an `approval` field, retained sessions kept stale profile modes, replay-gap rebuilds dropped `SafetyLog`, and substring clause matching could rewrite unfamiliar Hermes notes. Regressions in [`safety_log.rs`](../../crates/talaria-core/tests/integration/safety_log.rs), [`tool_view.rs`](../../crates/talaria-core/tests/integration/tool_view.rs), [`app.rs`](../../crates/talaria-app/src/app.rs), and [`rebuild.rs`](../../crates/talaria-app/src/rebuild.rs) lock in all seven invariants, alongside the theme pin updates (`catalogue.txt`, `docs/theme-tokens.md`, `legacy.rs`, `surfaces.rs`, and the four theme pin suites).

**Mechanism.** Smuggling internal metadata into `ToolCell.result` both breaks when Hermes omits `result` or returns non-object output and leaks internal keys into raw transcript pager output; placing `confirmed_approvals_off: Option<ApprovalsOffSource>` directly on `ToolCell` keeps wire payloads untouched and unforgeable. Similarly, `AppEffect::CommitLines` feeds `capture_notice` in full flight mode, so in-memory audit displays require a dedicated `AppEffect::CommitUnrecordedLines` path. Finally, Hermes only emits command approval verdicts from the `terminal` tool with exact scope phrases, and profile approval changes apply to every retained session sharing that profile while session bypasses remain session-scoped.

**Generalizable rule.** Store client-derived state on typed struct fields rather than mutating wire payload strings, route in-memory audit views through an unrecorded display effect, match exact wire phrases without loose substring fallbacks, and update all theme pin suites together when adding a public theme token.

## 2026-12-10 — Omit new default request wire keys and register new server requests in the contract decoder

**Evidence.** Regenerating `crates/hermes-contract` against Hermes v1.0.0 (`2e0157dd`) added
three non-`Option` default fields to existing request parameter structs
(`ClientCapabilitiesParams.device`, `McpServersTestParams.refresh`, and
`CanonicalSubmitParams.hermes_launched`) and four `device.*` entries in `x-server-requests`.
Recorded inbound frame replays passed unchanged, while outbound wire tests in
[`connect.rs`](../../crates/hermes-client/tests/integration/connect.rs) and
[`mcp_service.rs`](../../crates/talaria-app/tests/integration/mcp_service.rs) caught the new
keys, and [`prompts_server_requests.rs`](../../crates/talaria-app/tests/integration/prompts_server_requests.rs)
caught `device.*` requests falling through to `ServerRequest::Unknown`.

**Mechanism.** Hermes parameter models set `extra="forbid"` (`tui_gateway/contracts/base.py`),
and `cargo-typify` 0.8.0 emits `#[serde(default)]` or `#[serde(default = "...")]` without
`skip_serializing_if` on boolean and untagged-null union fields, so floor gateways (`v0.23.0`)
reject those calls when the fields are serialized unconditionally. Registering every such site
in `DEFAULT_KEY_OMISSIONS` inside
[`contract_gen.py`](../../tools/contract-gen/contract_gen.py) (with
`crate::overrides::is_device_null` for `Device::Null`) keeps unset defaults off the wire and
fails generation if an upstream schema reshapes the field. Separately,
`decode_server_request` in [`events.rs`](../../crates/hermes-contract/src/events.rs) uses a
hand-written `server_requests!` macro that silently falls back to `ServerRequest::Unknown`, so
adding new `ServerRequest` enum arms in callers without also adding the wire names in
`events.rs` loses the concrete method name on the refusal path.

**Generalizable rule.** On every Hermes contract bump above the compatibility floor, add new
non-`Option` default request fields to `DEFAULT_KEY_OMISSIONS` with an outbound wire-omission
test, and keep `server_requests!` in `crates/hermes-contract/src/events.rs` exhaustive with
`x-server-requests`.

## 2026-12-08 — Save helper model assignments one at a time

**Evidence.** The model roles page stayed on `Applying...` after two assignments requested
confirmation and the user answered one. The regression in
[`model_roles_flow.rs`](../../crates/talaria-app/tests/integration/model_roles_flow.rs)
reproduced the missing second prompt. It now checks both prompts, the order and confirmation
flag of every write, the saved result, and Escape returning to Profiles.

**Mechanism.** The reducer returned every helper write together. The executor could deliver a
second confirmation while the first was still on screen. Answering the visible prompt retried
the first waiting job, then the page waited for another answer with no prompt showing.
[`flow.rs`](../../crates/talaria-core/src/model_roles/flow.rs) now sends the next assignment in
display order only after the current one succeeds. Declining or failing stops the batch and
reads back the profile.

**Generalizable rule.** When any write in a batch can require its own consent, wait for its
outcome before issuing the next write.

## 2026-12-08 — Keep a reviewed plan bound to its prompt and its saved execution

**Evidence.** `an_earlier_turn_cannot_open_or_reject_the_next_draft` delivers both
outcomes for an earlier turn after the next draft exists. The planner only opens the
draft when the matching prompt completes. In the runner,
`hivecode_plan_resume_refuses_both_explicit_and_on_disk_script_replacements`
checks that neither a replacement argument nor changed stored source causes another
gateway call.

**Mechanism.** The handoff path identifies the draft and the submission identifier
identifies the turn allowed to publish it. For execution, the compiled script contains
the reviewed inputs, and a detached or resumed runner checks its saved hash before
using it. The manifest's copy of the assignments is for display.

**Generalizable rule.** Bind asynchronous review and execution to the exact request and
contents at each handoff.

## 2026-12-07 — Dropping a test server's socket does not always tell the client, so end the stream first

**Evidence.** `fallback_submit_completion_returns_rejected_or_lost_text_to_its_origin_once`
timed out twice on an Apple Silicon Mac (macOS 27.0.1) in whole-workspace runs and passed
alone. The stalled wait was the second `runtime.describe`, after the mock's
`kill_connection` in the lost-connection case with an empty composer. In a stalled run the
reconnect never started: the client's reader never ended, `lsof` showed the client's end
still `ESTABLISHED`, and `netstat` listed no server end at all. In 90 single runs with a
short pause after the kill, all 6 stalls were the runs where the mock dropped its socket
with 193 unread bytes (two requests) in it; with nothing unread the client read the end of
the stream, and with one unread request it read a reset. Under 96 copies in parallel the
unchanged test failed 94 of 1,152 runs on that Mac; under parallel load on Linux it failed
0 of 1,128. With the mock
shutting the stream down before the drop it failed 0 of 1,152 under the same load
([mock_gateway.rs](../../crates/talaria-app/tests/support/mock_gateway.rs)).

**Mechanism.** The mock answered a kill by dropping its socket and left it to the operating
system to tell the client. When requests the mock had not read were in that socket, macOS
sometimes removed the mock's end without the client's end learning of it. Why the kernel
does this was not found: short scripts that close a socket with one, two or three unread
segments got a reset or an end of stream every time, on both systems. The client was not at
fault. A connection that goes quiet is what its heartbeat is for, and that takes 15 to 45
seconds, longer than the test waits. A shutdown sends the end of the stream in order, so the
client reads it whatever happens to the socket afterwards.

**Generalizable rule.** A test that simulates a lost connection shuts the stream down
before dropping the socket; a drop alone is a signal only when the peer happens to be told.

## 2026-12-06 — A call to a Unix-only function must be gated where it is called

**Evidence.** `StartLock::take` carried `#[cfg(unix)]`, and `RunDir::build` called it behind
a runtime `if starting`, so no platform but Unix could compile the crate. CI builds Linux and
macOS only and passed. Review traced it from source. It was then reproduced on Linux by making
every `cfg(unix)` in the crate false and every `cfg(not(unix))` true and running
`cargo check -p talaria-workflow --lib --tests`: one error, `E0599` at the call. With the call
gated the same check exits 0
([run_dir.rs](../../crates/talaria-workflow/src/journal/run_dir.rs)).

**Mechanism.** A runtime condition removes nothing at compile time: both arms are compiled on
every platform. That check stands in for a missing runner only in part: code under
`cfg(windows)` and the Windows standard library are still never compiled by it.

**Generalizable rule.** Gate a call with the same `cfg` as the function it calls, and when CI
has no runner for a platform, type-check that platform's configuration by flipping the `cfg`.

## 2026-12-06 — Lock a marker file before it has its name

**Evidence.** The start lock was created as `start.lock` and locked a moment later. Review
paused the creating process between those two steps and the listing reported the new run as
`unreadable`, `missing manifest.json`. The file is now created under a temporary name, locked,
and renamed; `a_start_lock_is_held_before_a_reader_can_find_it` stops in that same interval
and finds no run listed, then `starting` from the rename on
([run_dir.rs](../../crates/talaria-workflow/src/journal/run_dir.rs)). The lock is also tested
on a plain file only: with a named pipe at `start.lock` the listing waited for a writer, and
with a link there it reported another file's lock; both failed first in
[runner_runs.rs](../../crates/talaria-workflow/tests/integration/runner_runs.rs).

**Mechanism.** Creating a file and locking it are two system calls, and a reader can run
between them. A lock belongs to the open file and stays with it through a rename, and a
rename is one step, so the name first appears on a file that is already locked.

**Generalizable rule.** Publish a lock file by renaming it into place after it is locked, and
open a path that others can fill without following a link or waiting on a pipe.

## 2026-12-06 — A line inside a file name is not a new message because it starts like one

**Evidence.** A nested repository named `docs`, a newline, `warning: draft` vanished from the
skipped paths on Git 2.43.0 and 2.53.0: no note, nothing in the commit message. The parser
ended a name at any line starting `error: `, `warning: ` or `fatal: `. It now ends one only
where a line opens one of the messages it reads, and
`a_name_whose_second_line_reads_like_a_git_message_is_kept_whole` and the real-Git test cover
both outputs ([save.rs](../../crates/talaria-workflow/src/worktree/git/save.rs)).

**Mechanism.** Git prints the name raw, so its lines are indistinguishable from other output
by a prefix alone. Only a name holding the complete opening of one of the parsed messages is
still ambiguous, and that case is left unrecognised.

**Generalizable rule.** When a tool prints an unescaped name inside a message, delimit by the
complete message forms you parse, never by a generic line prefix.

## 2026-12-06 — Stop a background writer before measuring where its output ends

**Evidence.** `runner_execute::resume_does_not_rerun_finished` failed on
`assertion failed: attach < poll` in 22 of 1,800 runs built from `main` at `60041987`, with
eight copies running at once. With the snapshot of sent frames taken after the first runner
is stopped, 800 of 800 runs passed beside 9 failures in 800 runs from `main` under the same
load ([runner_execute.rs](../../crates/talaria-workflow/tests/integration/runner_execute.rs)).

**Mechanism.** The first runner asks for its turn's receipt every 20 ms until it is stopped.
The test recorded how many frames had been sent, then stopped that runner, and read every
later frame as the resumed runner's. A poll sent between those two steps looked like the
resumed runner polling before it had reattached.

**Generalizable rule.** Stop a background writer before measuring where its output ends;
a snapshot taken while it still runs is not its last word.

## 2026-12-06 — Git before 2.53 reports an unborn nested repository in one line, and prints its name as it is

**Evidence.** On Git 2.43.0, `LC_ALL=C git add --all --ignore-errors -- :/` over a worktree
holding nested repositories with no commit wrote exactly one line for each and exited 1:
`error: 'nested/' does not have a commit checked out`. Issue #815 records that Git 2.53 and
later add `error: unable to index file 'nested/'` after it (upstream Git commit `6fe288bfbc`);
that second line was the only form the parser knew, so the save reported nothing skipped on
the older Git and `a_path_git_cannot_read_is_left_out_and_everything_else_is_saved` failed
there. Git 2.53.0, built from source during review, printed both lines for the same folder,
and the save tests pass against it.
The same run with folders named `qu'ote`, a name holding a tab, and a name holding a double
quote, a backslash and a newline printed each name raw between the single quotes, with no
C-style quoting. The parser and its tests are in
[save.rs](../../crates/talaria-workflow/src/worktree/git/save.rs).

**Mechanism.** These diagnostics write the name as it is; they do not go through the quoting
that `git status` and `git ls-files` apply to odd names (observed, not read from Git's
source). A parser test that feeds both lines together passes on every Git and hides the older
Git's single line. Unquoting a name that was never quoted would misname a folder whose real
name starts with a double quote.

**Generalizable rule.** Parse a tool's diagnostics from what each supported version actually
prints, captured from a real run, and test every version's form on its own.

## 2026-12-06 — A file lock belongs to the open file, so a child can inherit it and a reader's test can block its taker

**Evidence.** Issue #817: a new detached run listed as `interrupted` until its child took the
journal lock. The run folder now holds a `start.lock` that the launcher locks and hands to the
child as standard input.
`a_detached_run_lists_as_starting_until_its_runner_opens_the_journal` holds two real runners
before they open the journal and reads `starting`, then `interrupted` for the one killed
there and `running` for the other
([workflow_cli_mock.rs](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs));
`a_detached_runner_that_dies_while_starting_leaves_an_interrupted_run_under_a_live_launcher`
covers a launcher that lives on
([runner_execute.rs](../../crates/talaria-workflow/tests/integration/runner_execute.rs)).

**Mechanism.** `File::lock` on Unix is `flock`, which locks the open file description. A
child that receives that description keeps the lock after the parent closes its own
descriptor, and the kernel frees it when the last holder exits, so no process id has to be
trusted. Three details follow. `std::process::Command` owns the file given as standard input,
so the launcher's copy stays open until the `Command` is dropped. The child's descriptor 0
stays open for its whole life, so closing a duplicate does not unlock: the child must call
`unlock`. A reader tests the lock by taking it shared for an instant, so the launcher must
take it with the waiting `lock`, because `try_lock` can lose to a reader and fail a healthy
launch.

**Generalizable rule.** To show that a process is alive without trusting its id, give it a
locked file to hold; unlock it explicitly, and take it with a waiting lock wherever readers
probe the same file.

## 2026-12-06 — Two readers on one named pipe cannot be let through one at a time

**Evidence.** The first draft of the detached `starting` test held both launches on one named
pipe that stood in for the roster file. The write meant for the second launching command went
to the first run's waiting runner instead, the second command never got its roster, and the
test ran for ten minutes until it was stopped. One pipe per launch fixed it
([workflow_cli_mock.rs](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs)).

**Mechanism.** Opening a pipe for writing completes as soon as any reader has it open, and
the bytes go to whichever reader reads first. Nothing ties a write to the reader it was meant
for.

Opening the pipe to write is a wait as well: it lasts until a reader has the pipe open, and
for ever once that reader has died. Review found the fixture's cleanup joining a thread stuck
there. The fixture now opens the pipe without waiting (`ENXIO` while no reader has it) and
tries again until a reader is there, the fixture is dropped or a minute has passed. It also
kills its runner once only, from a process id it read at launch: a number read again after
the process has gone may belong to another process.

**Generalizable rule.** When a test pauses real processes on a named pipe, give each process
its own pipe and bound every wait on a child, the open of the pipe included.

## 2026-12-06 — A session is ended only after the record that explains its end is on disk, and a failed end must not hold up the others

**Evidence.** Issue #818 measured a confirmed `workflow stop` that sent no `session.detach`:
Hermes kept the stopped session open for about 300 seconds and then ended it as
`ws_orphan_reap`. The stop now sends one detach for each
session after that session's `turn_settled` record is written
([execute.rs](../../crates/talaria-workflow/src/runner/execute.rs),
[durable.rs](../../crates/talaria-workflow/src/journal/durable.rs)). The independent tests in
[v096_workflow_lifecycle.rs](../../crates/talaria-workflow/tests/v096_workflow_lifecycle.rs)
read the journal at the moment the detach reaches the gateway. Removing the rule for a runner
that holds no subscription made
`a_resumed_runner_that_follows_no_session_sends_no_detach_and_reports_none` fail with the note
`session.detach: this connection holds no subscription`.

**Mechanism.** The detaches run as tasks beside the loop that confirms the other sessions,
each bounded by the stop's deadline and all joined before the journal closes. Waited on in
line, one detach the gateway never answers would use up the deadline and leave sessions that
did settle recorded as unconfirmed. A resumed runner asked to end a session it never followed
again has no subscription to give up; the port refuses before sending anything, and reporting
that as a session left open would be false.

**Generalizable rule.** Order a teardown call after the durable record it depends on, run it
beside the remaining work under the same deadline, and tell "nothing of mine to release"
apart from a release that failed.

## 2026-12-06 — A test filter that matches nothing passes

**Evidence.** `cargo test -p talaria-cli --test integration -- workflow_cli_mock` printed
`running 0 tests` and exited 0 with 157 tests filtered out. The file
`workflow_cli_mock.rs` is included into the `workflow_cli` module only under the
`workflow-mock` feature
([workflow_cli.rs](../../crates/talaria-cli/tests/integration/workflow_cli.rs)), so its tests
are named `workflow_cli::...` and exist only with
`cargo test -p talaria-cli --features workflow-mock --test integration -- workflow_cli::`.

**Mechanism.** A filter is matched against test names, not file names, and Cargo reports
success when nothing matches. A file pulled in with `include!` under a feature contributes
neither its file name nor, without the feature, any test.

**Generalizable rule.** Read the count of tests a verification command ran before taking its
exit code as evidence.

## 2026-12-06 — Diagnostics on a timed path must not wait for the disk, and a bounded flush is not a correctness check

**Evidence.** Issue #814. The recovery test in `crates/talaria-app/tests/integration/acp_wire.rs` timed out in five of ten workspace runs because the application and the scripted agent each created and synced one file per trace event inside the timed exchange. `crates/talaria-app/src/acp/fixture_trace.rs` now keeps at most 32 events in memory and publishes one file per process when its guard drops; `agent_trace_stays_in_memory_until_the_agent_ends` failed before the change with four files present mid-exchange. In `crates/hermes-client/tests/redaction_properties.rs` the per-case `assert!(writer.flush_within(Duration::from_secs(2)))` failed two of ten runs without reading the recording; the test now finishes the writer once, reports its error, and checks all 32 request and reply pairs and every event and blob. Its run time fell from 8.58 s to 1.74 s on the same host.

**Mechanism.** A file sync takes as long as the disk queue makes it take, so twenty of them inside a five-second window turn disk load into a protocol failure. A killed process loses its buffered trace, so the reader reports a missing closing file as `ACP_TRACE_INCOMPLETE <role>` instead of guessing; a process that exits through `std::process::exit` must drop the guard first, because `exit` runs no destructors. `flush_within` returns `false` for both a missed deadline and a dead writer, so asserting on it tested disk latency and hid the cause.

Review of PR #830 found that the rewritten redaction scan read events reserialized from the typed reader, which drops top-level fields it does not know; a copy of the recording with a forbidden value in such a field passed. The scan now reads the rows as written, and the typed events serve only the pair checks.

**Generalizable rule.** Buffer test diagnostics in memory and publish them once, outside the measured exchange; check recorded output after the writer's fallible completion, scan for leaks in the bytes as written rather than a typed view of them, and add a control that fails each check for its own reason.

## 2026-12-06 — A loopback listener does not belong to the test until the test identifies its client

**Evidence.** Issue #813. On a shared host, unsolicited `GET / HTTP/1.1` requests reached test listeners bound to `127.0.0.1:0` and were taken for the client under test. Each fixture now has a test that sends that request before and during its scripted exchange: `crates/hermes-client/tests/integration/audio_relay.rs`, `crates/hermes-client/tests/support/peer.rs`, `crates/hermes-client/tests/concurrency_probe/offline.rs` and `crates/talaria-app/tests/integration/voice_client_transport.rs`. Each failed against the old fixture for the reason recorded in the earlier runs (route assertion, WebSocket handshake panic, `unexpected_routes: 3`, the 100 ms accept assertion) and passes now. A control in each file shows a wrong route from the real client is still reported.

**Mechanism.** The fixtures gave the first accepted connection the next scripted reply, or counted any request, or read "a connection arrived" as "the client called". Where the test builds both ends, the server half is now the connection that comes from the client half's own address. Where the client is a library, the fixture passes over only the bare root request, which that client never sends, answers it 404, and hands every other request to the script unchanged. The voice refusal check reads the request instead of timing `accept`, and returns an accept failure as an error.

Review of PR #830 found that the voice fixture passed over any bare `GET /`, including one carrying the relay client's ticket, so a worker that contacted the relay on the wrong route would have read as silent; a request with a ticket or credentials now counts as contact (`an_authenticated_root_request_counts_as_contact`).

**Generalizable rule.** Match an accepted connection to the client the test started, by address or by request and its credentials, before it consumes a scripted reply or a counter; never treat `accept` returning as proof of who called.

## 2026-12-06 — A child started with an emptied environment writes its coverage profile wherever it starts

**Evidence.** Issue #812. Before the change, `cargo llvm-cov nextest -p smoke -p talaria-cli -p talaria-bench` left 88 `default_*.profraw` files in package directories (64 under `crates/talaria-cli`, 22 under `tools/bench`, 2 under `tools/smoke`). After forwarding the destination in every harness that calls `env_clear()`, five further runs left none. The issue attributed all 64 command-line profiles to the warm-up launch in `crates/talaria-cli/tests/support/mod.rs`; measuring one test module at a time showed 24 came from `tests/integration/workflow_lessons_cli.rs` and 2 from `tests/integration/cli_args.rs`, which the issue did not list. The destination rules are unit-tested in `tools/smoke/tests/support/mod.rs` (`child_profile_tests`), `crates/talaria-cli/tests/support/mod.rs` and `tools/bench/src/pty.rs` (`coverage_profile_tests`), and each harness has a test that names its own child by process id and looks for that child's profile where the tests were started.

**Mechanism.** An instrumented program with no `LLVM_PROFILE_FILE` falls back to `default_%m_%p.profraw` in its working directory, so clearing the environment sends coverage to the package directory instead of the collector. The earlier guard in the smoke harness looked for the literal text `%m`, which the collector's numbered form `%24m` does not contain, so it also fell back. A relative pattern follows the child into whatever directory it changes to.

**Generalizable rule.** Wherever a test clears a child's environment, pass on the coverage destination as an absolute path, and recognise specifiers by parsing them (`%p`, `%m`, `%<n>m`, with `%%` as a literal). Measure which test writes a stray file before trusting a report of where it came from.

## 2026-12-06 — A process a test kills must not leave its coverage profile in the shared collector

**Evidence.** Issue #812 named one case: the smoke test that makes the client kill a fake `hc`. Three instrumented runs on a busy host showed a second: `llvm-profdata show` rejected one profile in the first run and two in a later one, of 0 and 1,150,976 bytes where a whole one is 1,900,144, and every one had been written by the `talaria` binary. One belonged to a child that `captured()` in `crates/talaria-cli/tests/support/mod.rs` killed on its deadline (the test reported exit code `None`). After the change, three more runs, one of them with nine deadline failures at a load average near 35, left no unreadable profile among 4,919 to 6,556, and `cargo llvm-cov report` merged them.

**Mechanism.** The instrumented runtime writes the profile as the process ends. A kill that lands during that write leaves an empty or shortened file, and one such file fails the merge for the whole run. Production code that kills a child cannot be asked to care about coverage, so the fake `hc` that the client kills gets a destination inside its own temporary folder, set by its wrapper script. A harness that does the killing itself knows the process id: `discard_killed_profile` in the command-line and benchmark harnesses removes that process's file from the collector after the process is reaped, and leaves the file of a process that ended on its own.

Review of PR #830 found that the first version selected every file that began with the pattern's prefix and the process id, so `run-412.log` would have gone with `run-412-9001_0.profraw`; `profiles_of` now matches the whole file name, and `only_the_killed_process_loses_its_profile` keeps same-id `.log` and non-profile files as controls.

**Generalizable rule.** Whoever kills an instrumented child owns its profile: route it somewhere private beforehand, or delete it by process id after reaping, matching the whole file name the pattern produces. Never let a killed process write into the shared collector.

## 2026-12-06 — Do not write a script from a test process that also starts other processes

**Evidence.** On the unmodified branch, 12 of 30 direct runs of the smoke `hc_cli` tests failed with `Text file busy (os error 26)` when the client ran a wrapper script the test had just written. After `write_executable` in `tools/smoke/tests/support/mod.rs` and `tools/smoke/tests/integration/hc_cli.rs` wrote the script through a child `sh`, 0 of 30 runs failed. `cargo nextest` hides the fault because it runs each test in its own process.

**Mechanism.** Tests in one binary run on many threads. While one thread holds a new script open for writing, another thread starts a process; that child inherits the open handle until it replaces itself, and the kernel refuses to execute a file that anything holds open for writing. Closing the file in the writing thread does not help, because the inherited copy is still open.

**Generalizable rule.** A test that writes an executable and then runs it must not hold the write handle in the multi-threaded test process: write it from a child process, or run those tests one process per test.

## 2026-12-06 — A build started from inside a coverage run must not inherit the coverage wrapper

**Evidence.** Issue #812. When the debug binary is stale, `debug_binary()` in `tools/bench/tests/integration/real_binary.rs` runs `cargo build -p talaria-cli` into the ordinary `target` folder. Started from a coverage run, that build inherited `RUSTC_WRAPPER`, which named `cargo-llvm-cov`, and its `__CARGO_LLVM_COV_*` settings. One forced run left 43 instrumented executables in `target/debug`, among them `talaria` and the `talaria-cli` build script. Later plain builds reused those build scripts, and each one wrote a `default_*.profraw` file into the folder it ran in. A plain `cargo test` left one in `crates/talaria-cli`, and a plain `cargo build` left two in the `ring` and `rustls` source folders of the cargo registry. Now the nested build removes those variables: the same forced run left no instrumented executable, and the plain build after it left no profile in the repository or the registry. `a_nested_build_drops_only_the_coverage_wrapper` failed against an empty placeholder and passes now.

**Mechanism.** cargo-llvm-cov instruments through a compiler wrapper named in the environment, and a later build without the wrapper reused the instrumented build scripts instead of rebuilding them. A build script runs in its package's source folder, so an instrumented one with no `LLVM_PROFILE_FILE` writes its profile there; for a dependency that folder is the shared registry, which no repository check looks at.

**Generalizable rule.** A test that starts cargo must remove the coverage wrapper variables or build into a folder of its own; instrumented output must never reach a target folder that plain builds share.
## 2026-12-06 — A two-call operation carries its own name through both replies

**Evidence.** Denying a tool and telling Hermes what to do instead is `session.steer` followed
by `approval.respond`. The steer's reply names no approval, and the application applied queue
replies to whichever session was in front when they arrived. A reply that came back after a
session switch, a settled approval or a reconnect would have denied the wrong card or resent
the text in the wrong session. [Pending correction](../../crates/talaria-app/src/app.rs),
[oracle](../../crates/talaria-app/tests/v096_approval_correction.rs)

**Mechanism.** The application keeps one pending entry per approval and sends the steer, and
the fallback prompt, with a small token naming the connection, the originating session, the
approval and the attempt. The completion message returns that token, so it finds its own entry
or nothing. The entry also owns the typed text until Hermes takes it. An approval that settles
or is replaced while a call is outstanding only marks the entry retired; removing it then
would drop the text the late reply still has to hand back.

**Generalizable rule.** When a reply cannot name what it answers, send the name with the call
and bring it back with the completion, and keep the caller's data until that completion
arrives even if the reason for the call has gone.

## 2026-12-06 — Text shown while a session comes back to the front must be lines, not a cell

**Evidence.** Correction text owed to a session that was not in front was added as a notice
cell in the same update that reopened that session. The cell was in the session state and
never reached the screen. [Return of correction text](../../crates/talaria-app/src/app.rs)

**Mechanism.** Opening a session draws its history and then treats every cell present as
already drawn. A cell added during that same update is counted as history without having been
part of what was drawn. Committed lines are a separate effect that runs after the history, so
they appear, which is also how a failed `/retry` returns its prompt.

**Generalizable rule.** Anything that must be visible right after a session switch goes out
as committed lines in that update, never as a transcript cell added during the switch.

## 2026-12-06 — A card that locks itself needs the application to confirm or release the lock

**Evidence.** The approval card must ignore every key, including Ctrl+C and paste, from the
Enter that sends a correction until the denial settles, across the card being dropped and
rebuilt. A lock held only by the card is lost on rebuild; a lock held only by the application
leaves a gap between the key press and the next draw.
[Card stack](../../crates/talaria-tui/src/prompts/stack.rs)

**Mechanism.** The card sets a local lock when it emits the intent. Each sync the application
reports the corrections it carries, and that report replaces the local lock: an entry keeps the
card locked in the reported phase, and no entry releases it, which is how a busy queue hands
the card back. The fleet view borrows the same stack, so its key, paste and drawing routes
take a variant that never offers the row and answers nothing while a correction is pending.

**Generalizable rule.** Bridge the gap with a local lock, but let the owner of the operation
confirm or release it on every sync, and give borrowed surfaces a route that cannot start it.

## 2026-12-06 — A test reply written to "the current socket" races when the app holds two

**Evidence.** With the fleet view enabled the application holds two gateway connections, and
the mock gateway writes a raw frame to whichever socket it accepted last. A held `session.steer`
reply reached the fleet connection on about half of the runs and the test timed out. A second
case sent `/resume` as soon as the new connection's first request was seen and was refused as
not connected. [Oracle](../../crates/talaria-app/tests/v096_approval_correction.rs)

**Mechanism.** Which connection is accepted last depends on start order, and a connection that
has sent its first request has not yet been reported as connected to the application.

**Generalizable rule.** In a wire test, answer a held request on the socket that carried it,
and wait for the application's own sign that it reconnected before driving it again.

## 2026-12-06 — A start with an admission nobody named belongs only to an unnamed submit

**Evidence.** A second viewer's prompt that this client first sees in `message.start` (the
`queued` row was never received) was drawn as zero cells, and the start took this client's own
waiting prompt instead. [Shared session oracle](../../crates/talaria-app/tests/v096_shared_session.rs),
[queue rules](../../crates/talaria-core/src/queue/flow.rs)

**Mechanism.** A typed prompt's `message.start` payload is empty; its text exists only in the
`session.info` row, which Hermes publishes right after the start. The old fallback gave any
unrecognised start to the oldest waiting submit, as it did before admissions existed. A submit
whose receipt already named its admission cannot be that start, so only a submit Hermes has not
named may take it. The guess is remembered until the started row or the submit's receipt shows
whose start it was; a wrong guess keeps the cell already drawn and frees the admission.

**Generalizable rule.** When an event identifies its owner by an id, never assign it by arrival
order to a local item that already holds a different id, and keep any guess revisable until the
message that names the owner arrives.

## 2026-12-06 — A live and a stored safety refusal pair by tag, not by text

**Evidence.** The live refusal shows the completion's `text` (for example `⚠️ … safety filter
rejected the request`), while the reopened row shows Hermes's stored notice (`This message was
refused by the model's safety filter — try a different query.`). Comparing them as notices
reprinted the transcript after a gap, and comparing only by wording would let a local error with
the same words count as the refusal. [Gap recovery](../../crates/talaria-app/src/rebuild.rs),
[tag](../../crates/talaria-core/src/session/cell.rs)

**Mechanism.** Hermes soft-deletes a refused turn and keeps only its user row, tagged
`content_refused` with the notice in `display_metadata`. Gap recovery skipped every notice
without a body as this client's own, so the stored refusal looked new. Tagging both refusal
notices lets recovery pair them while ignoring text and the live-only error descriptor. A stored
refusal is never passed over, so one the screen never showed is drawn.

**Generalizable rule.** When two producers describe the same fact in different words, give the
fact a typed marker and match on the marker; never match on wording that a person could also
produce.


## 2026-12-06 — A notice drawn from a live event needs the same body as its stored row

**Evidence.** Hermes v0.23.5 publishes a plugin card as `plugin.card` and also stores it as a
user row with `display_kind = "plugin_card"`. The gap test fails when the live notice has no
body: recovery commits the card a second time.
[Gap regression](../../crates/talaria-app/tests/integration/session_flow.rs),
[one drawing rule](../../crates/talaria-core/src/session/injected.rs)

**Mechanism.** After a replay gap, `crates/talaria-app/src/rebuild.rs` compares what was shown
with the fresh snapshot, and it only counts notices that carry a body, because a notice without
one is this client's own and has no stored counterpart. A live card drawn without a body is
therefore invisible to the comparison and the stored row draws it again. The stored row's own
text is a line Hermes wrote for the model (`[<plugin> posted a card <hash>]`), so the card is
the row's display text, and a row without display text draws nothing.

**Generalizable rule.** When Hermes both sends an event and stores a row for the same thing,
draw both through one rule that yields equal notices with a body, and never fall back to the
stored row's text unless it was written for a person.

## 2026-12-06 — Compare the oldest supported contract before moving the generation pin

**Evidence.** Diffing the Hermes v0.23.0 contract against v0.23.5 by schema found one received
type that gained required fields, `BotRelayDeliverResult`, and one request type whose unset
newer fields serialize as `null`, `ProfilesCreateParams`. Talaria calls neither through the
generated type: it never calls `bot_relay.deliver`, and it builds `profiles.create` as plain
JSON. [Range decode tests](../../crates/hermes-contract/src/events.rs)

**Mechanism.** The revision the bindings are generated from and the oldest gateway Talaria runs
against are separate facts. Generation only proves the newest shape. A field that became
required in a result fails to decode on an older gateway, and a v0.23.0 request schema forbids
undeclared parameters, so a newly generated field that is always serialized would be refused
there.

**Generalizable rule.** Before moving the pin, list every received schema with newly required
fields and every sent schema with new always-serialized fields since the oldest supported
release, and confirm no caller uses them.

## 2026-12-06 — An unknown-event test must use a name no contract can gain

**Evidence.** Two tests used `groups.changed` as their unrecognised event. Hermes v0.23.2 added
that notification, so both failed once the contract typed it.
[Workflow view test](../../crates/talaria-workflow/tests/integration/progress_live.rs),
[app test](../../crates/talaria-app/src/app.rs)

**Mechanism.** The unknown-event diagnostic fires only for a type the decoder cannot name.
Borrowing a plausible real name makes the test depend on which Hermes release the bindings came
from.

**Generalizable rule.** Name a made-up event (`future.unlisted`) in unknown-event tests, and
test each newly typed event separately for the absence of the diagnostic.

## 2026-12-06 — Disambiguate a colliding inline enum at the new site, not the old one

**Evidence.** Unmodified generation from Hermes v0.23.2 and later stops with
`inline string enum title collision: Kind`: the new usage bar's `plan|topup` shares a title
with the claim nudge's `trial|connector`. Dropping the title at `NousUsageBar.kind` only
yields a new `NousUsageBarKind` and leaves `Kind` unchanged.
[Generator exceptions](../../tools/contract-gen/contract_gen.py)

**Mechanism.** Typify names an inline enum from its title, falling back to the parent schema
and property. Removing the title from the older site would rename an existing Rust type and
every use of it.

**Generalizable rule.** Resolve a generated-name collision by changing the newcomer, so no
existing type name moves.

## 2026-12-06 — `git worktree add -b` creates the branch before it checks the folder

**Evidence.** On Git 2.43.0, `git worktree add -b <branch> <path> <base>`
against a folder that already holds a file exits 128 and leaves `<branch>`
behind; `git worktree add --detach <path> <base>` exits 128 and creates
nothing. `name_race_retries_once` and `name_race_lost_twice_leaves_no_branch`
failed on the old code with the unused branch still listed.
[Worktree tests](../../crates/talaria-app/tests/integration/worktree_git.rs) ·
[creation](../../crates/talaria-app/src/worktree/prepare.rs)

**Mechanism.** The retry assumed a refused add had written nothing, so it
picked the next name and left the first branch in the repository. Adding the
tree detached settles who owns the folder before any branch exists. The branch
is then created inside the tree with `git switch -c`, which refuses a name that
exists. A cleanup that deletes "its" branch when the tip equals the base commit
would delete another launch's branch made at that same commit, so a lost branch
name removes only the detached tree.

**Generalizable rule.** Claim the contested resource first with a command that
creates nothing else, and delete only what a later step can prove it created.

## 2026-12-06 — An event with no identifier is matched to its owner and dated by its transport

**Evidence.** Hermes v0.23.5 (`a428f534`) emits `voice.interrupted` with an
empty payload from `_fd_trip` in `tui_gateway/methods_voice.py`.
`old_connection_frame_leaves_replacement_speech_active` holds an interrupt that
connection 1 carried, replaces the connection, starts a new read-aloud and then
delivers the held frame.
[Voice interruption tests](../../crates/talaria-app/tests/v096_voice_interrupt_detach.rs) ·
[handler](../../crates/talaria-app/src/app.rs)

**Mechanism.** The app records the session, connection and audio epoch of the
read-aloud it starts, and an interrupt stops playback only while that owner is
still speaking at that epoch. That check compares the read-aloud's connection
with the current one. It says nothing about the frame, so a frame an older
connection carried matched a read-aloud started on the new connection. The
frame is dated by what carried it: the replay flag, the connection generation
on the inbound event, and the stream position that rejects a repeated sequence
number. A fresh frame with none of those against it stops whatever is playing,
because the wire cannot say which utterance it meant.

**Generalizable rule.** When an event names no instance, record the owner when
the instance starts and reject the event on transport evidence, checking the
event's own connection as well as the owner's.

## 2026-12-06 — Only a `stopped` reply shows the gateway microphone closed

**Evidence.** Hermes v0.23.5 answers a `voice.record` stop with `stopped`, with
`busy` and reason `wake_owned`, or with error 4016 or 5025
(`tui_gateway/methods_voice.py`). `detach_warns_when_gateway_reports_busy` and
`detach_warns_when_gateway_refuses_the_stop` returned `Confirmed` on the old
code. [Detach tests](../../crates/talaria-app/tests/v096_voice_interrupt_detach.rs) ·
[settlement](../../crates/talaria-app/src/voice.rs)

**Mechanism.** The detach treated any result and any gateway error as a
confirmed stop, so a microphone another client owned, or a stop that failed,
left without the warning. The outcome now keeps each reply apart: no capture, a
refused start, `stopped`, another status, an error code, an expired budget and
a lost reply. The warning is written exactly when the outcome is not one of the
first three. A start refused with 4015, 4016, 4019 or -32601 opened no
microphone; a start that failed with 5025 may have.

**Generalizable rule.** Confirm a release only from the reply that states it;
keep every other reply, error and silence as its own unconfirmed outcome.

## 2026-11-29 — A chat approval must identify the plan it reviews

**Evidence** `crates/talaria-app/src/hivecode_plan/tests.rs` covers approval after
the lead rewrites a draft, an unanswered revision request, and two profiles
with the same session identifier.

**Mechanism** Talaria gives each request its own draft path and checks the
session identifier in the file. Local edits save to a separate file named for
its content digest. Both review modes send the lead the approved path and the
digest of the exact bytes. Asking for a revision clears the chat approval
prompt while keeping the last valid draft available for review.

**Generalizable rule** Bind approval to the bytes the operator reviewed and
clear the approval prompt when the conversation moves back to drafting.

## 2026-11-29 — Record a heartbeat timeout before reconnecting

**Evidence.** The heartbeat regression lets one silent connection reconnect,
then blocks the next connection attempt. It checks the disconnect events before
shutdown and the pin reason in the finished manifest.
[Heartbeat flight regression](../../crates/hermes-client/tests/heartbeat_flight.rs)

**Mechanism.** A gateway can stop answering while its socket stays open.
Recording only when the socket is later replaced or closed loses the heartbeat
timeout that triggered recovery.

**Generalizable rule.** Record the cause when the liveness check detects it so
retention does not depend on whether recovery succeeds.

## 2026-11-29 — Flight discovery shares the causal report's token budget

**Evidence.** Listing 40 older flights before inspecting a 600-event flight used
8,237 estimated tokens across the two commands before the listing was bounded.
[Flight command regression tests](../../crates/talaria-cli/tests/flight_cli.rs)

**Mechanism.** Each additional manifest adds a row to the list. Even one row
can grow with every bookmark. The default list limits both row count and row
size while preserving the flight identifier for follow-up queries.

**Generalizable rule.** Measure every command in a budgeted workflow together,
with fixtures that exercise both the number of records and their size.

## 2026-11-29 — A flight event becomes readable when its newline arrives

**Evidence.** The crash recovery test appends an incomplete final row to a cast
and an event stream. The live tail test appends a record while a reader follows
the open flight. [Flight command tests](../../crates/talaria-cli/tests/flight_cli.rs)

**Mechanism.** A writer can be interrupted between writing a JSON value and
writing its newline. A live reader must retain those bytes for the next read.
Once the writer closes, a reader can return earlier records and report the
unfinished tail. [Bundle reader](../../crates/flight-recorder/src/query.rs)

**Generalizable rule.** Use the writer's record delimiter to distinguish a
complete append from bytes still in flight.

## 2026-11-29 — Start flight capture after each command accepts its arguments

**Evidence.** The command-line flight tests exercise early-dispatched commands,
usage errors, both placements of `--no-flight`, and an unwritable destination.
The metadata test reads the finished bundle and checks its exit code.
[Command-line flight tests](../../crates/talaria-cli/tests/flight_capture.rs)

**Mechanism.** Talaria dispatches several commands before its interactive
argument parser runs. Each command starts the recorder after its own parser
accepts the invocation. The binary owns shutdown so recording continues
through runtime teardown and uses the command's actual exit status.

**Generalizable rule.** Initialize a persistent side effect at the point where
the entry point taking responsibility for it has accepted the request.

## 2026-11-29 — Count recorder drops when the event queue is full

**Evidence.** Eight producers submitted 1,024 events to a queue with 1,024 slots.
The recorder refused events on the reviewed commit. The regression test checks
that all 1,024 reach disk in sequence order and the flight stays unpinned.
[Writer and regression test](../../crates/flight-recorder/src/writer.rs)

**Mechanism.** Producers shared a lock to assign sequence numbers in queue order.
A failed attempt to acquire that lock counted as an overflow before the producer
had tried to send its event.

**Generalizable rule.** Count queue overflow at the send that reports a full queue.

## 2026-11-28 — A refresh lock must live on a file that saving never replaces

**Evidence.** `refresh_waits_on_the_token_lock` holds `File::lock` on `<name>.json.lock` and
shows a refresh waiting, then using the token another holder saved, with no refresh call.
Saving a token replaces the token file through `NamedTempFile::persist`.
[Refresh lock](../../crates/hermes-client/src/remote/native_auth.rs),
[lock path](../../crates/hermes-client/src/remote/token_store.rs),
[regression test](../../crates/hermes-client/tests/integration/remote_auth.rs)

**Mechanism.** An advisory lock belongs to an open file, that is to one inode. `persist`
renames a new inode over the token path, so a lock on the token file stops nobody who opens
the path after the save. The lock therefore sits on a separate file that is created but never
written, truncated or replaced. Opening it with `create(true)` needs an explicit
`truncate(false)` to pass `clippy::suspicious_open_options` on Rust 1.98.1. `NOFOLLOW` alone
still opens a FIFO or another user's file planted at that path, so the open also checks
`is_file()` and the owner, as `load` does. The wait for the lock has no limit: a process that
dies releases it, and a healthy holder finishes within the 15-second HTTP deadline. On a
filesystem without advisory locks the lock call fails, and refresh fails instead of running
unguarded.

**Generalizable rule.** Lock a sidecar file that nothing replaces, never a file that is saved
by atomic rename, and re-read the protected file after the lock is taken.

## 2026-11-28 — A card set between frames must start its own key guard

**Evidence.** Review of the usage-limit card found that Enter could confirm a model switch the
moment the card appeared, when the previous screen update was a second old.
[Prompt-card regression test](../../crates/talaria-tui/tests/integration/prompt_cards.rs)

**Mechanism.** `set_usage_limit` gives no time, so the first version reused the previous
`sync` time as the card's focus time. By the time the card was drawn, its 250 ms guard had
already expired. The card now marks that it needs focus, and the next `sync` or key press
starts the guard.

**Generalizable rule.** Start an input guard from the moment the new thing takes focus,
never from a timestamp recorded for an earlier screen.

## 2026-11-28 — A one-shot fleet list must ask a resting session how its turn ended

**Evidence.** `talaria fleet list --json` reported a finished `--bg` session as `idle`
with `outcome: null` on every run. The new wire test reproduced it: before the fix the
row was `Idle` with no outcome, and after it the row is `Done` with `Completed`.
[Fleet wire test](../../crates/talaria-app/tests/integration/fleet_wire.rs)

**Mechanism.** The registry only asks for an outcome when it watches a turn end or sees
the message count rise. A one-shot list connects after the turn ended, so it sees
neither. The one-shot registry now probes each live session it first sees at rest, and
the first round's gate stays shut until those probes answer. The gate's own limit, one
call timeout, and each probe's deadline bound the wait. The `--watch` registry and the
interactive application leave this off: they would announce, as just finished, turns
that ended before they attached.

**Generalizable rule.** A snapshot reader that joins late must ask for state that a
long-lived reader learns from watching transitions, and the long-lived reader must not
inherit that question.

## 2026-11-28 — A late picker connection can take focus out of search

**Evidence.** The terminal test held the side connection open until the user
typed `needl` and Ctrl+C sent the foreground interrupt. When the connection
completed, the query stayed visible but the footer switched from “Esc clear”
to “Esc close” and the next character did not appear.
[Terminal regression test](../../crates/talaria-cli/tests/integration/working_row.rs)

**Mechanism.** The picker opened in list mode before the side connection
responded. The same opening event was then reused to populate its connection
scope. That event changed the editing mode even though the user was already
in the search field.

**Generalizable rule.** Preserve the user's editing mode when an asynchronous
response supplies data to an already open view.

## 2026-11-26 — A running child can go quiet during a tool call

**Evidence.** During a two-child terminal run, one child finished in three seconds. The
other stayed on the Hermes roster throughout a 40-second terminal command. Its live
events named the model, and its stored session reported the configured effort.
[Subagent display regression test](../../crates/talaria-tui/tests/integration/subagent_view.rs)

**Mechanism.** A roster poll confirms ownership. An unchanged tool count on that poll
does not establish new activity. Talaria times the gap since the last child event or
roster progress, and looks up the model and effort using that child's stored session ID.

**Generalizable rule.** Keep task lifecycle, last observed activity, and configuration
separate when displaying delegated work.

## 2026-11-26 — The effort picker needs a readable model name on the terminal background

**Evidence.** Reusing Homebrew's status-bar model colour in the picker measured
3.54:1 against black in true colour and 2.23:1 in 16 colours. The picker now
uses its own model-name colour. The built-in theme readability test passed in
all four colour modes, and a terminal capture confirmed the lavender model
name and purple selection in Homebrew.
[Theme readability test](../../crates/talaria-tui/tests/integration/theme_readability.rs)

**Mechanism.** Inline controls draw on the terminal background. Copying a
foreground from a nearby control also copies its contrast limitations. The
picker resolves its model, filled track and selection against that background.

**Generalizable rule.** Check the actual text cells at each supported colour
depth when reusing a colour on another surface.

## 2026-11-25 — A startup warning hid the new conversation screen

**Evidence.** A fresh `talaria` launch lost the wing and all three shortcuts as
soon as the command catalogue reported the `/plan` collision. A terminal test
reproduces that sequence, opens the work panel and sends the first message.
In the installed build, a 130-column launch showed the wing and route labels.
Resizing to 40 columns showed all three compact commands.
A live Muse reply replaced the opening while the warning stayed in scrollback.
[Startup regression test](../../crates/talaria-cli/tests/integration/cli_process.rs)

**Mechanism.** Both layouts used the presence of any transcript row to decide
whether a conversation had started. Warnings and diagnostics can arrive before
the first message. Both layouts now recognize those notices, and the workspace
places its opening below the rows the notices use after wrapping.

**Generalizable rule.** Check the new conversation screen again after startup
requests return, including a response that adds a warning.

## 2026-11-25 — Interrupting from an overlay must preserve its input

**Evidence.** A running session now receives a single interrupt while the session
picker is in search mode. The next character extends the same query. A separate
setup test interrupts session creation before its reply arrives and checks that
the late session detaches without submitting the request.
[Terminal and gateway test](../../crates/talaria-cli/tests/integration/working_row.rs) ·
[Setup tests](../../crates/talaria-core/tests/integration/configure_state.rs)

**Mechanism.** Individual overlay handlers returned before the common keyboard
handler. The application also treated an immediate interrupt as a request to
close the slash list. Handling the physical chord before the overlay and keeping
Escape distinct in the application preserves both the interrupt and the draft.

**Generalizable rule.** Test the key at both ends. Check what the gateway receives
and what the user can still type in the field afterward.

## 2026-11-25 — A saved key preview can look like editable input

**Evidence.** With a saved OpenCode Zen key in a disposable Hermes profile, the
empty editor drew a blank row above the key's saved suffix. Ctrl+U erased a typed
or pasted draft. Pressing it on the newly opened form produced no visible change.
[Provider key tests](../../crates/talaria-core/tests/integration/providers_keys.rs)

**Mechanism.** The terminal owns the masked input. Hermes supplies the saved
suffix separately. An empty mask and a clear action with no feedback made the
suffix look like the value the user was editing.

**Generalizable rule.** Label an empty replacement field and give its clear action
visible feedback. Verify clearing with an existing saved value as well as a draft.

## 2026-11-25 — OpenRouter account state and the profile key are stored separately

**Evidence.** In a disposable profile, Hermes 0.23.4 rejected OpenRouter in
`model.save_key`. Its environment endpoint saved a synthetic key and the next
Providers inventory showed it. Calling only `model.disconnect` left that key in
the profile even when the command reported success. The provider service tests
exercise success, refusal, missing keys and interrupted replies.
[Provider service tests](../../crates/talaria-app/tests/integration/provider_service.rs)

**Mechanism.** The model key handler looks up the provider in a registry that
omits the built-in OpenRouter route. Its environment entry still belongs to the
selected profile. Talaria saves it through the profile's gateway ticket. Removing
credentials calls the account and environment operations and checks their replies.

**Generalizable rule.** Check credential changes by reopening the inventory and
verifying each affected store in a disposable profile.

## 2026-11-25 — Keyboard shortcuts depend on the focused overlay

**Evidence.** A code review of `terminal_input_actions` in `crates/talaria-cli/src/run.rs`.
Kanban used to discard every Ctrl, Alt, and Super key. Ctrl-C closes the session picker,
interrupts the turn on cron, model roles, and settings, and quits setup on a second
press. The full notes are in
[docs/handoff/2026-11-25-tui-usability/README.md](../handoff/2026-11-25-tui-usability/README.md).

**Mechanism.** Each overlay branch in the input router chooses its own meaning for
Esc, Ctrl-C, and Ctrl-Z. Text fields sometimes return before those chords are
considered.

**Generalizable rule.** Check each shortcut with the list and its text fields
focused. Exercise suspend and resume from a shell that supports job control.

## 2026-11-25 — A failed worker can leave a usable report

**Evidence.** The fake gateway tests in
`crates/talaria-workflow/tests/integration/report_recovery.rs` cover a failed turn,
an unusable reply, and replay after deleting the worker folder. They also cover
a stale file and a file that fails validation.

**Mechanism.** Talaria records what was at the declared path before the attempt.
When the reply fails, Talaria validates the changed file against the worker's
schema and stores its bytes in the run journal's blob store. The recorded outcome
names both the failure and the evidence.

**Generalizable rule.** Keep validated evidence with a failed outcome, and make its
storage independent of the worker's checkout.

## 2026-11-24 — Searching a folded provider should preserve how the list was left

**Evidence.** The model browsing tests in `crates/talaria-core/tests/integration/model_browse.rs`
search for a model in a folded provider, clear the query and check that focus returns to
the same folded heading. They also cover clicking while offline and reloading the catalogue.

**Mechanism.** The picker stores expansion by provider slug. A search shows matching routes
from every provider in the current view. Clearing the filter can hide the selected route,
so the reducer uses its provider to recover a visible place in the list.

**Generalizable rule.** Keep the user's fold choices separate from a search's temporary
expansion and restore focus by identity when a selected result disappears.

## 2026-11-24 — Marking a model must preserve its place in the list

**Evidence.** In the running picker with 375 models, Ctrl+F moved a model from
its provider on rows 3–13 to a new Starred group on rows 1–11.
The regression in `crates/talaria-tui/tests/integration/picker_frame_render.rs`
checks the model name's screen position, the visible row range and the next Down
at three terminal sizes.

**Mechanism.** Talaria tracked the provider and model correctly. The All view
then promoted the starred route and removed its original row. Keeping the
catalogue in provider order lets the marker change in place. The Starred view
owns the separate shortlist.

**Generalizable rule.** For an in-place list action, check the selected item's
screen coordinates and the item reached by the next navigation key.

## 2026-11-24 — A theme needs a readable selection after its fill disappears

**Evidence.** Homebrew uses bright green text on a deep green selection. In an inline picker,
painting the selection fill as text put deep green letters on black. The inline selection test
in `crates/talaria-tui/tests/integration/theme_file_contrast.rs` covers this case. The screen
checks in `crates/talaria-tui/tests/integration/theme_readability.rs` also exercise the
converted colour pairs, including tool text reused on the review panel's secondary background.

**Mechanism.** Inline pickers omit background fills to preserve the terminal's scrollback.
The selection now uses the readable side of its colour pair and retains an underline. On a
16-colour terminal, independent conversion can also collapse two distinct colours into one.
Talaria checks the converted foreground against the surfaces where it is drawn.

The independent review found a second case in the Terminal theme. Its foreground
and background both use the emulator default. Removing reverse video left a selected
slash command the same colour as the next one. Talaria now preserves reverse video
for this pair. The inline Terminal selection test in
`crates/talaria-tui/tests/integration/theme_file_contrast.rs` checks that the
emulator owns the background and the selected row keeps its underline.

**Generalizable rule.** Check contrast on the finished screen after removing fills or reducing
colour depth. Checking the original palette alone misses both failures.

## 2026-11-24 — A short terminal could hide the choice that Enter would send

**Evidence.** The short-window question test in
`crates/talaria-tui/tests/integration/prompt_cards.rs` moves to the 25th choice
and checks the question, visible selection, and submitted answer in six rows.

**Mechanism.** The old card rendered the first 16 options and then kept its last
lines when space ran short. Moving the selection did not change that window.
The answer pane now places its window around the selection. Mouse input uses
the row positions from that same draw, including wrapped answer text.

**Generalizable rule.** Check the option an operator can see against the value
Enter will send after scrolling and resizing.

## 2026-11-24 — Preview a light theme on a dark physical terminal

**Evidence.** In a real terminal, previewing Paper on a dark background showed
dark brown text on black. The colour catalogue contained the correct light
background. The inline writer discarded it before drawing the preview.

**Mechanism.** The composer and preview now paint the authored pair when the
selected theme and terminal have opposite backgrounds. New scrollback uses the
terminal's foreground when the selected text colour would be hard to read there.
The regression in `crates/talaria-tui/tests/integration/theme_file_contrast.rs`
checks both directions and verifies the native background used by the writer.

**Generalizable rule.** Exercise both directions of a theme change in the actual
terminal as well as inspecting its resolved colour pairs.

## 2026-11-24 — A finished child agent can have failed

The work panel assigned a check mark to every recent completion. The recent history
kept the goal and identifier but dropped the outcome when a child was pruned.
`RecentCompletion` in `crates/talaria-core/src/subagents/tree.rs` now retains that state.
The mixed-outcome test in `crates/talaria-tui/tests/integration/work_panel_content.rs`
checks that a failed and a successful child get different markers.

**Generalizable rule.** Keep the outcome when projecting a terminal event into history.

## 2026-11-24 — A paste could look correct in the composer and reach a skill as a label

**Evidence.** The terminal regression `a_collapsed_paste_reaches_each_skill_as_multiline_text`
in `crates/talaria-cli/tests/integration/cli_process.rs` pastes five lines through a
pseudo-terminal and inspects the arguments received by a test gateway. The original
direct skill call received the label. The corrected direct and Hivecode calls receive the lines.

**Mechanism.** Ordinary submission expanded the stored paste. Skill dispatch and
some queue actions branched off earlier and forwarded the display string. A held
workflow could also outlive the composer that owned its paste.

**Generalizable rule.** Test what each submission route delivers, including the
text returned to the editor if an asynchronous request is refused.

## 2026-11-23 — Resume failed the agents a run stop interrupted, because their stop had no finish record

**Evidence.** A run was stopped and resumed (journal of that day: `turn_settled` with
`stopped_by: run_stop` at one sequence, then on resume a `call_finished` failed with "the runner
stopped it because the run was being stopped"). Later a `hermes update` restarted the gateway
under the same run: the gateway interrupted the running turn, the runner noted a run stop and was
killed as a tool subprocess before it journaled anything else. Code:
`crates/talaria-workflow/src/journal/durable.rs` (the settled-turn branch); test
`a_turn_the_run_stop_ended_is_run_again_by_the_next_execution`.

**Mechanism.** Resume reruns a call whose last record from an earlier execution is a failed or
stopped finish. A run stop cancels the engine first, so the interrupted call gets a settled turn
but no finish. The next execution read that settled turn as a plain failure of its own and
finished the call failed, which made it wait for a second resume.

**Generalizable rule.** When recovery keys on a terminal record, check every path that can end
without writing one; the interrupted path usually writes less than the failed path.

## 2026-11-23 — A test fixture gave a session two ids the real gateway never sends

**Evidence.** Left arrow never went back from a workflow agent's session on a real gateway.
`origin_row` (`crates/talaria-app/src/workflow_origin.rs`) remembered the session a person came
from only when its stored id differed from its runtime id. The Hermes session authority returns
one id in both fields (`gateway/session_controls.py`, the resume result builds both from
`ref.session_id`; 8 of 8 sessions in a run journal of that day had equal ids). Every test passed
because the fixtures used `runtime-origin` and `stored-origin`. Test:
`an_origin_whose_runtime_and_stored_ids_are_equal_is_remembered`.

**Mechanism.** The fixture's shape was invented, then a rule was written against the fixture.
The rule ("no stored id of its own") described a state the gateway does not produce, and it
excluded the only state it does produce.

**Generalizable rule.** Take the shape of gateway data in a fixture from a recorded reply of the
gateway the user runs, and include that shape in the tests of any rule that compares its fields.

## 2026-11-23 — The journal wrote a record before checking it

**Evidence.** A restart request for an agent waiting on a retry made the resume append a
`call_finished` line the journal's own grammar rejects. The writer synced the line and only then
applied the grammar, so every later open failed and the run could not be resumed
(`crates/talaria-workflow/src/journal/store.rs` `append_inner`; test
`a_record_its_call_cannot_take_is_refused_before_it_reaches_the_file`).

**Mechanism.** Validation ran after the durable write, in an append-only file.

**Generalizable rule.** Validate a record before it reaches an append-only log, never only after.

## 2026-11-23 — A "we did this" note was written before the action and outlived it

**Evidence.** Run-stop notes were written for every target before any stop was sent; a target
whose stop never went out kept its note, and a person's later stop of that turn was blamed on the
runner (`crates/talaria-workflow/src/runner/execute.rs` `settle_stop`; test
`a_run_stop_that_was_not_sent_leaves_no_note_behind`).

**Generalizable rule.** Write the note next to the action, and remove it only when the action
certainly did not happen.

## 2026-11-23 — A fake gateway showed turns the real one cannot

**Evidence.** The review found `use-reply` waiting forever on a resumed runner while every test
passed: the fake gateway's `next_reply` scanned every stored turn, and Hermes's snapshot lists
only queued and started turns (`crates/talaria-workflow/src/journal/fake_gateway.rs`). The fake
now shows a client only turns made while it was subscribed, or queued or running when it
subscribed.

**Mechanism.** The tests proved behaviour that does not exist in Hermes.

**Generalizable rule.** A fake may show only what the real service can show.

## 2026-11-23 — `git add --ignore-errors` still exits 1

**Evidence.** One unreadable file made the whole save of an agent's work fail, although git had
indexed everything else (`crates/talaria-workflow/src/worktree/git/save.rs`). Writing the tree
also runs the clean filter on entries git must re-read, so filter overrides go on every command
that touches the temporary index, and a filter is only switched off with `required=false` beside
empty `clean` and `process`.

**Mechanism.** The option tolerates per-file errors but reports them in the exit status, and the
caller treated any non-zero status as failure.

**Generalizable rule.** When a git option tolerates per-file errors, judge by the exit status
and the error output together.

## 2026-11-23 — A replayed run cannot say why money is unknown the way a live run can

**Evidence.** Only the cost Hermes reports is journaled; money priced from the price list is not
(`crates/talaria-workflow/src/runner/execute.rs`, the replay path). The replay said "Hermes has
no price for the models used" for a run the live path had priced.

**Mechanism.** One message was written for two code paths that know different things.

**Generalizable rule.** A message about why a value is missing describes what the code that
built that value knows.

## 2026-11-23 — A free-text argument swallowed words that look like flags

**Evidence.** `workflow lessons add --run R pass --cwd to check` exited 2 until the positional
argument got `trailing_var_arg` and `allow_hyphen_values`
(`crates/talaria-cli/src/workflow_lessons.rs`, test `lesson_text_may_name_flags`).

**Generalizable rule.** A free-text positional argument needs both settings and a test with a
hyphen word.

## 2026-11-23 — A relayed stop was read as a provider timeout

**Evidence.** A real run's planner ended with turn exit reason `interrupted_during_api_call` and
the text "waiting for model response (80.0s elapsed)". Talaria's reason was the fixed text
"stopped in Hermes (outcome 'interrupted')" (`crates/talaria-workflow/src/hermes/policy.rs`). The
calling agent found the 80 seconds in the journal, concluded the provider had an 80 second limit,
moved every long phase to other models and reported that as fact. The stop was an explicit stop
request sent from a Talaria window showing the agent's session.

**Mechanism.** Talaria dropped Hermes's detail and did not say who asked for the stop, so the
only number the reader could find was an elapsed time, which reads like a limit.

**Generalizable rule.** When relaying a stop, say that it was a stop, who asked when known, and
what any number in the text means.

## 2026-11-23 — A runner can adopt a turn another window started on the same session

**Evidence.** Hermes's session authority serves a turn's receipt to the same owner for any
admission on the session, and every frame carries its admission id. The runner's Hermes port now
remembers every admission it sees (`crates/talaria-workflow/src/hermes/port.rs`), and the
`use-reply` answer takes the next settled turn as the parked call's result.

**Mechanism.** The owner rule is per session owner, not per connection, so a turn typed into the
agent's session from a Talaria window is visible to the runner.

**Generalizable rule.** Check the authority's owner rule before assuming a client can read only
the turns it started.

## 2026-11-23 — A free-text status field let whole phases silently not run

**Evidence.** In two real runs an agent answered `complete` where the script tested for `done`:
reviewers reviewed the wrong branch in one, and the verify and playtest phases never ran in the
other. Talaria already enforces `enum` with a full JSON Schema validator and one correction turn
(`crates/talaria-workflow/src/hermes/validate.rs`); the skill never said to use it.

**Mechanism.** A plain string field accepts any word, and the script's branch simply did not run.

**Generalizable rule.** Any field a script branches on gets an `enum`, and the prompt names the
same words.

## 2026-11-23 — A trial run reported declared phases as if it had reached them

**Evidence.** `workflow check` filled its report from `meta.phases`, so a trial run that returned
at the first phase listed all nine (`crates/talaria-workflow/src/script_check.rs`).

**Mechanism.** Declared and observed were the same field.

**Generalizable rule.** Report what a probe observed, not what the script declared.

## 2026-11-23 — Git runs hooks on a plain update-ref

**Evidence.** The test `a_repository_hook_does_not_run_when_the_branch_is_made` fails without
`-c core.hooksPath=/dev/null` (`crates/talaria-workflow/src/worktree/git/save.rs`).

**Mechanism.** Every reference transaction runs the `reference-transaction` hook from
`core.hooksPath`, and configuration written by an agent can point that anywhere.

**Generalizable rule.** Any git command that writes references in an agent's folder switches the
hooks path off.

## 2026-11-23 — A branch's age comes from its reflog, not from its commit

**Evidence.** The test `a_branch_that_existed_before_the_run_is_never_deleted`
(`crates/talaria-workflow/src/worktree/git/manage.rs`). Reflog times come from the committer
date, and `%gd` with `--date=unix` reads them back.

**Mechanism.** A branch made during a run can point at an old commit, and an old branch can point
at a new one.

**Generalizable rule.** Judge when a branch was created from its reflog, never from the commit it
points at.

## 2026-11-23 — A test that spaces key presses with sleeps measures the machine

**Evidence.** The process-level test for a held interrupt key wrote one press every 40 ms from the
test thread. It passed locally and failed on the macOS CI runner with "a held interrupt key
interrupted the turn": the runner stretched the sleeps past the 110 ms settle time, so the stream
arrived as separate taps. The repeats now go in one write, each as the unambiguous CSI-u form of
the key, and the two taps that follow use the same form, which shows it is read as the interrupt
key (`crates/talaria-cli/tests/integration/idle_after_close.rs`).

**Mechanism.** The test's timing was part of its input, and a loaded machine changed the input.

**Generalizable rule.** When a test feeds timed input to a program, make the timing that matters
impossible for a slow machine to change: send what must be close together in one write, and leave
only generous gaps to sleeps.

## 2026-11-23 — A held key reaches a terminal program as ordinary presses

**Evidence.** Talaria asks the terminal only for the basic keyboard mode
(`crates/talaria-tui/src/terminal.rs`), so auto-repeat events are not marked as repeats. The first
two-press rule for the interrupt key dropped events marked as repeats, and its test built such an
event by hand; a real terminal never sent one, so holding Esc interrupted the turn. A reviewer
found it by reading which keyboard mode is switched on.

**Mechanism.** The guard and its test agreed with each other and not with the terminal.

**Generalizable rule.** When a rule depends on the kind of a key event, check that the terminal
mode in use can produce that kind before relying on it, and tell a held key from separate taps by
timing when it cannot.

## 2026-11-23 — A rule for one key action is routed by the resolved action, not by the outcome

**Evidence.** The composer returned the same outcome for the interrupt key and for Ctrl+C, so a
rule for "the interrupt key, pressed twice" could not be applied where the outcome was handled.
The key is now resolved in the key map and sent as its own action, `UserAction::InterruptKey`
(`crates/talaria-cli/src/run.rs`, `crates/talaria-app/src/app.rs`); the pure timer is
`InterruptConfirm` in `crates/talaria-core/src/rewind/esc.rs`.

**Mechanism.** Several keys shared one outcome, and the outcome had forgotten the key.

**Generalizable rule.** When a rule applies to one key action but several keys give the same
outcome, split the action before the outcome is formed.

## 2026-11-23 — A user's git settings can make a folder that holds work look empty

**Evidence.** With `status.showUntrackedFiles=no` in a user's git configuration, `git status
--porcelain --ignored` prints nothing for a folder that holds untracked and ignored files. The
cleanup command read that as clean and would have removed the worktree; a reviewer reproduced the
loss in a scratch repository. Every status call Talaria makes now passes
`--untracked-files=normal` (`crates/talaria-workflow/src/worktree/git/manage.rs`,
`worktree/git.rs`, `runner/leftover.rs`).

**Mechanism.** The command's answer depended on configuration the code did not set.

**Generalizable rule.** When a decision to delete rests on a tool's output, pass every option that
changes what the tool lists; do not inherit them.

## 2026-11-23 — The cache-read split assumes one agent lives across a session's turns

**Evidence.** Talaria takes a turn's cache reads as the rise in the session's running figure. That
holds while Hermes keeps one agent for the session. Where Hermes builds a new agent for each turn
(its managed-worker sessions), the figure is per turn, and a turn Talaria does not settle moves
its cache reads into the next settled turn. In those cases Talaria gives a turn too few cache
reads and counts too many tokens, so a budget can stop a run early but is never passed unseen
(`crates/talaria-workflow/src/tokens.rs`). Not seen on a live gateway.

**Mechanism.** A running total restarts when the thing that keeps it is rebuilt.

**Generalizable rule.** When deriving a share from a running total, decide which way the error
falls when the total restarts, and make it fall on the safe side.

## 2026-11-23 — Hermes reports a turn's tokens per turn and its cache reads as a session running total

**Evidence.** A settled turn's `usage` holds that turn's input, output and total tokens, with
cache reads folded in. The `result` beside it holds `cache_read_tokens` for the whole session so
far (`crates/talaria-workflow/tests/data/hermes/recorded/live_text_agent_on_fixture.jsonl`: total
3,170, cache reads 1,601). Talaria now journals the running total with each turn and takes the
difference from the same attempt's previous turn (`crates/talaria-workflow/src/tokens.rs`). This
corrects the entry below, which said a settled turn has no breakdown. The running-total reading
rests on the Hermes source; both recordings in the repository are single-turn.

**Mechanism.** Two fields in one message count different spans, and both are called tokens.

**Generalizable rule.** Before subtracting one count from another, find out whether each is per
turn or running, and keep the raw running value so a replay derives the same share.

## 2026-11-23 — A test that passes alone and fails in a full run may be a race, not a slow machine

**Evidence.** `progress_detach_keeps_runner_alive` failed in four full runs and passed alone every
time, so it was put down to load and its 20 second limit was raised to 60. It then failed at 60
seconds. A backtrace named the wait: the test pressed the pause key, waited for the pause file,
and pressed the key again to resume. The view learns that its pause was written from a message
that arrives after the file exists, so a second key before that message asked to pause again and
the file never went away (`crates/talaria-workflow/src/progress/live.rs`,
`ProgressKey::PauseRun`). The test now waits for the view to show the pause; it passed 8 of 8
where it had failed about one run in two.

**Mechanism.** The test waited on a file the effect wrote, not on the state the next key reads.

**Generalizable rule.** When a timeout is raised and the test still fails, stop calling it load
and get a backtrace. In a test that types keys, wait for the screen to show the state the next key
depends on.

## 2026-11-23 — Parse git output with `-z`, and a folder of only ignored files is one entry

**Evidence.** `git status --porcelain` quotes a path with a space or a non-ASCII letter, so a name
compared against the quoted text never matched; the cleanup command now uses `-z`
(`crates/talaria-workflow/src/worktree/git/manage.rs`). Git also reports an untracked folder that
holds only ignored content as one entry for the parent, so `app/` with only `node_modules` inside
shows as `app/`.

**Mechanism.** The human format is escaped for a terminal, and git collapses what it can.

**Generalizable rule.** Use `-z` whenever a program reads git's output, and check what git reports
for a nested case before matching on a folder name.

## 2026-11-23 — "Not running" is not "finished": a free lock says only that no runner is alive

**Evidence.** The first version of `workflow worktrees remove` refused a run only while a process
held the run's lock file. An interrupted run and a parked run both have a free lock, and their
agents may still be working at the gateway, so a clean folder with no commits yet would have been
deleted under a live agent (`crates/talaria-workflow/src/runner/worktrees.rs`). Review caught it
before it was installed. The command now needs a final run state unless forced.

**Mechanism.** One fact (no runner process) was read as another (no work in progress). The work is
done by gateway sessions that outlive the runner.

**Generalizable rule.** Before deleting what a run owns, ask the journal whether the run ended,
not the lock whether a process is alive.

## 2026-11-23 — A folder git calls clean can still hold files that removing it deletes

**Evidence.** `git status --porcelain` does not list ignored files, and `git worktree remove`
deletes them. A worktree counted as clean could lose a local settings file or notes without a word
(`crates/talaria-workflow/src/worktree/git/manage.rs`).

**Mechanism.** "Nothing to commit" was taken to mean "nothing to lose".

**Generalizable rule.** Judge what a deletion loses with the same breadth as the deletion: count
ignored files, and check every ref that can hold the work, the folder's own HEAD included.

## 2026-11-23 — A gateway's completion notice shows the end of the output, cut back to a whole line

**Evidence.** The notice the gateway sends when a background command ends keeps the last 2,000
characters and then cuts back to the first line break. `talaria workflow run --json` ended with
one line of some 36,000 characters, so the notice carried nothing. The command now prints one
short plain line after the result: the run, the outcome, the spend and how to read the result
again (`crates/talaria-cli/src/workflow.rs`).

**Mechanism.** Output written for a parser was also read through a window that only fits short
lines.

**Generalizable rule.** Anything a notice reader will see must end with a short line that stands
on its own.

## 2026-11-23 — A token total folds in cache reads on one path and splits them on another

**Evidence.** In a recorded session the live usage event reports input tokens without cache reads
(1,567) beside cache reads (1,601); the settled turn's usage reports input tokens of 3,168, the
sum, with no breakdown. Run and agent totals, and the token budget, come from the settled figure
and the live total, so both include cache reads. Text output now says "including cache reads".

**Mechanism.** Two reports of the same turn use one field name for two quantities.

**Generalizable rule.** Say what a total includes wherever a person reads it, and check which path
a number came from before comparing two of them.

## 2026-11-23 — Compiling a script without running it means never calling the wrapper

**Evidence.** The syntax stage of `workflow check` evaluates the body as a function expression and
does not call it. A body that closes the wrapper early runs at top level all the same, and with no
time limit the check hung; it now uses the engine's own time slice
(`crates/talaria-workflow/src/engine/syntax.rs`).

**Mechanism.** The wrapper is text around user text, so user text can end it.

**Generalizable rule.** Give every evaluation of user code the limits a real run has, even one
meant only to compile.

## 2026-11-22 — A failure that repeats identically is a rule, not bad luck: trace it upstream

**Evidence.** A workflow agent's conversation was compressed three times and each attempt was
rolled back with `storage_unavailable` within milliseconds of a paid summary; the conversation
then grew until the provider refused it. The profile had `compression.in_place: false`. In that
mode Hermes publishes a child session and validates the chain from parent to child, and the query
that finds a parent's continuation leaves out children whose source is `tool`. Talaria creates
every workflow agent session with that source (`crates/talaria-workflow/src/hermes/frames.rs`), so
the check could never pass. The same query is present in the release Talaria was tested against.

**Mechanism.** Two things that are each reasonable met badly: an old profile setting that selects
a legacy code path, and a client that labels its sessions in a way that path does not support. The
error text named storage, which pointed away from both.

**Generalizable rule.** When an upstream error repeats with the same text and timing, read the
upstream code path before adding a guard around it, and compare the profile's settings with the
upstream defaults first. A setting that differs from the default is the cheapest suspect.

## 2026-11-22 — A fixed field list in the journal filters what the turn policy can see

**Evidence.** A failed agent was recorded as "agent failed: no reason given" although Hermes had
sent both a reason code and a message. `settled_record` in
`crates/talaria-workflow/src/journal/durable.rs` copied a fixed list of result fields and `error`
was not on it; the policy read `error` first. The policy's test built its input by hand, so it
passed. The fix keeps `error`, and its tests send a realistic receipt through `settled_record` and
then the policy; removing the field from the list makes four of them fail.

**Mechanism.** The record that stores a value and the code that reads it were tested separately,
each against its own idea of the shape.

**Generalizable rule.** Test a policy through the code that stores its input.

## 2026-11-22 — Hermes's step cap is neither a failure nor a clean finish

**Evidence.** A capped turn settles with outcome `completed`, `completed: false`, `failed: false`,
an exit reason of the form `max_iterations_reached(N/M)` and a reply written with tools switched
off. Talaria failed a turn only when `failed` was true, so a review that had been stopped at its
cap was recorded as a full success (`crates/talaria-workflow/src/hermes/policy.rs`).

**Mechanism.** One flag was read where three fields together carry the meaning.

**Generalizable rule.** Classify a turn from the outcome, the completed flag and the exit reason
together, never from one of them.

## 2026-11-22 — A test can pin the outcome that hides the defect

**Evidence.** `ctrl_c_graceful_then_resume_and_hard_kill` asserted that a run ended `completed`
after a graceful stop and a resume. In that scenario the cancelled agent is finished as failed on
resume, so the run it pinned as completed contained a failed agent. It now ends
`completed_with_failures` and the assertion says so.

**Mechanism.** The test recorded what the code did when it was written. The good-looking word made
it read as a check of correct behaviour.

**Generalizable rule.** When a test pins a healthy-looking outcome, read the scenario for anything
that outcome should have reported.

## 2026-11-22 — After a reset Hermes keeps the session id and swaps the conversation under it

**Evidence.** After a context overflow Hermes reset the agent's session. The id Talaria held
stayed valid, the stored conversation behind it was replaced, and a queued notice about a finished
background process then ran as a new turn there, with none of the agent's brief. Talaria had
detached the id it knew, which only ends an idle session
(`crates/talaria-workflow/src/hermes/port.rs`). The sweep added here re-reads the session after a
failed call and cancels or interrupts work the run did not start. It was built from the Hermes
source and exercised against a scripted gateway only.

**Mechanism.** An unchanged identifier was taken as proof that nothing behind it had changed.

**Generalizable rule.** When a call ends, read the session again and compare what is stored with
what was bound. Until the sweep has been seen working against a real gateway, treat a route it
could not confirm quiet as busy.

## 2026-11-22 — A plain `git status` in a folder an agent wrote to can run a program

**Evidence.** A test plants a `core.fsmonitor` script in a repository and shows `git status`
running it; with `-c core.fsmonitor=false` it does not run
(`crates/talaria-workflow/src/runner/leftover.rs`). The older worktree code ran plain git in the
same folders (`crates/talaria-workflow/src/worktree/git.rs`). Both now switch off `core.fsmonitor`
and `core.untrackedCache`, skip submodules and take no optional locks, and the leftover check
looks only at folders under the run's own worktrees directory.

**Mechanism.** Git executes programs named in repository configuration. A worker with a terminal
can write that configuration, and the command then runs outside the gateway's approval rules.

**Generalizable rule.** Run git in agent folders only with those options off and only in folders
Talaria created. This removes the easy cases; it is not a sandbox, because the worker already runs
as the same user. Git filters remain a known gap.

## 2026-11-22 — The rendered skill's size depends on the length of the Hermes home path

**Evidence.** `SKILL.md` has an 8192 byte limit that is checked after rendering
(`crates/talaria-workflow/src/skill/mod.rs`). Each `@@TALARIA_COMMAND@@` becomes the command with
a `HERMES_HOME='<path>'` prefix, and the file used it seven times. A file well under the limit as
written failed fourteen install tests, whose temporary home paths are long. Two uses inside prose
were replaced with the bare subcommand and a pointer to the full command below.

**Mechanism.** The limit was measured on text whose length depends on the machine.

**Generalizable rule.** Count each placeholder as its longest plausible expansion when budgeting a
rendered file, and keep the placeholder out of running prose.

## 2026-11-22 — A reworded diagnostic line is also a contract for recorded screens

**Evidence.** Rewording the doctor row for the Hermes version required changing three recorded
screen files under `docs/fixtures/smoke/` and a wording constant in the smoke tool, which match
the exact text.

**Mechanism.** A line written for people was also read by a tool.

**Generalizable rule.** Before rewording a doctor line, search `tools/` and `docs/fixtures/` for
the old text.

## 2026-11-22 — A skill installed into Hermes can be rewritten by Hermes itself

**Evidence.** A session with the workflow mode on kept building the project by hand instead of
proposing a workflow. The installed `talaria-workflows` skill no longer matched the copy Talaria
ships: its `SKILL.md` had been edited many times and a reference file had been added, each time
by Hermes's background self-improvement review after a session that used the skill. The added
text told the agent to build first. Talaria's roster already computed that the skill was
modified, and nothing showed it. The fix compares the installed files with the install record
(or with the built-in copy when no record exists) when the mode turns on, when a session reopens
with it on and before a routed prompt, and names `/hivecode reinstall`
(`crates/talaria-app/src/hivecode_files.rs`, `crates/talaria-core/src/hivecode.rs`).

**Mechanism.** Hermes treats every skill in a profile as its own to improve. A client that
installs instructions there and depends on their wording has handed them to another writer. The
drift is silent, cumulative, and looks like the model ignoring the feature. A weaker model was
suspected first; the transcripts showed the cheaper model following the rewritten text exactly.

**Generalizable rule.** When behaviour depends on a file another program may edit, record what
was installed, compare before relying on it, and tell the user in one line when it differs.

## 2026-11-22 — A rename changes sort order, and recorded screens hold single characters

**Evidence.** Renaming the multi-agent mode across 88 files compiled and linted cleanly, and
three tests failed: two compared a name list with a hand-sorted expectation in which the old
name sorted last, and one compared a view with a recorded file that stores each cell's character
separately, where a text search for the old word finds nothing
(`crates/talaria-workflow/tests/integration/builtins_scripts.rs`,
`crates/talaria-app/tests/integration/hivecode_app.rs`,
`crates/talaria-tui/tests/support/view_colours.rs`).

**Mechanism.** A search and replace keeps every string consistent with itself and breaks every
fact that depended on the old string's position in an order or on its spelling being stored one
character per record. The compiler cannot see either.

**Generalizable rule.** After a rename, run the whole test suite before anything else, and
expect order-sensitive expectations and per-character recordings to need regenerating by their
own tools.

## 2026-11-22 — A list that remembers "just created" must forget it on delete and rename

**Evidence:** crates/talaria-core/src/profiles/mod.rs `forget()` and `registry_answered()`; roster.rs `join_roster` adds every name in `created` younger than 40 s; test profiles_state::a_deleted_or_renamed_new_profile_does_not_come_back (commit 520e2a53).

**Mechanism:** The create flow keeps a (name, time) memo so a new profile shows as "starting" before any Hermes source lists it. The join adds memo names even when no source lists them. Delete and rename arrived later and never touched the memo. A profile deleted within 40 s of its create was rebuilt by every refresh. After the 40 s expiry tick, which only re-labels rows, it stayed as "not discovered" until the user pressed r. The same applied to a renamed profile's old name.

**Generalizable rule:** Any local memo that can add a row the server does not list must be cleared, or moved, by every operation that removes or renames that row, including when the outcome is unknown.

## 2026-11-22 — A view with elapsed time needs the clock in its state

**Evidence:** ProfilesState::update stores `clock_ms` after taking the `before` view, and a one-second Timer::Progress drives the redraw (commit 520e2a53).

**Mechanism:** view() takes no clock. Storing the clock after the `before` snapshot makes a tick change the view, so the existing tick-redraw comparison emits Redraw without a new effect type.

**Generalizable rule:** Store the input clock after snapshotting the previous view, or tick-driven redraws compare equal and never fire.

## 2026-11-22 — Gap recovery must compare what the screen drew with what the gateway stores, not with what it streamed

**Evidence:** crates/talaria-app/src/rebuild.rs (same_cell_content, shown_prefix, earlier_step_reasoning, recap_follows). Tests in crates/talaria-app/tests/integration/session_flow.rs: gap_after_a_routed_prompt_hermes_folded_keeps_what_was_shown and gap_after_a_tool_turn_with_end_of_turn_reasoning_keeps_what_was_shown.

**Mechanism:** Gap recovery decides whether to reprint by matching the rows already shown against the fresh snapshot, in order. The gateway's stored form differs from the live form in ways that carry no meaning. (1) A routed skill request is stored with every run of whitespace folded to one space, while the live cell keeps the line breaks as typed. (2) The end-of-turn message carries only the last step's reasoning, so the live view draws one recap block marked latest_step. The stored history keeps a reasoning block for every step, including the tool-calling steps the live view never drew, and the stored blocks never carry the recap flag. An exact cell-by-cell comparison read both as real differences and reprinted the transcript. The fix compares user rows by their words and reasoning rows by their text. When the live turn shows a recap, the match passes over stored reasoning that a tool row follows within the same turn.

**Generalizable rule:** When reconciling a live view with a stored snapshot, list every field and every row the gateway changes or adds on the way to storage. Normalise or skip exactly those, and keep a control test showing that a real difference still triggers the reprint.

## 2026-11-22 — A live-region section that ignores the terminal's rows will squeeze the rows the user is answering

**Evidence:** crates/talaria-tui/src/palette/effort.rs (lines and lines_cut, the cap and the bottom-row scroll); crates/talaria-app/src/app/choice.rs (cards, yield_to_card); crates/talaria-tui/tests/integration/effort_scale_render.rs.

**Mechanism:** LiveView::layout gives the later sections their rows first. A selector pushed after the composer, with no height cap, therefore takes rows from the composer, the working row and any question card above them. It also draws from the top, so the key hint row at the bottom is the part that gets cut.

**Generalizable rule:** Every live section that sits below the composer takes the terminal's row count and caps itself, the way palette_height does. It drops optional rows before essential ones, and keeps its bottom (hint) row when cut. A section that holds no keys while a prompt card is up should close for the card, not share rows with it.

## 2026-11-22 — A proposal check and a chooser must read one list

**Evidence:** commit c5995e57, `crates/talaria-core/src/settings/values.rs` (`offered_value`, `choice_offers`, `many_offers`) and `crates/talaria-core/src/configure/validate.rs` (`check_proposed`). The regression tests are `configure_validate::every_value_every_chooser_offers_is_a_valid_proposal` and `settings_state::a_shared_list_answer_reaches_the_other_key_that_uses_it`.

**Mechanism:** A built-in choice table was added so that `/config` could offer value lists for keys the gateway types as plain text. `value_kind` began returning the chooser kind for those keys. The `/configure` validator still checked the chooser kind against the gateway schema's own `options`. That list is empty for plain-text keys and wrong for the corrected ones, so every AI proposal for about 80 keys was refused. The chooser itself was fine, because it built its rows from a different function. A sweep test that pushes every value the table offers through the validator caught all of them at once. In the same area, a fetched list was stored per list but accepted per asking key. Two keys sharing one list therefore dropped each other's answers.

**Generalizable rule:** When two code paths decide "is this value allowed" for the same setting, make both call one function, and pin them with a sweep test over the whole table rather than a few spot checks.

## 2026-11-22 — A conversation flag set at submit time must wait for the prompt to start

**Evidence:** commit 375da33c; `crates/talaria-app/src/app.rs` `hivecode_note_conversation`, `crates/talaria-core/src/queue/mod.rs` `QueueState::skill_waiting`; test `a_routed_prompt_behind_a_waiting_skill_prompt_carries_the_skill_too`.

**Mechanism:** Hivecode marked the workflow skill as loaded the moment a skill-carrying prompt was submitted, even when it only joined the gateway queue. A second routed prompt then went out as a one-line reminder. Removing the first prompt from the queue re-armed only future prompts, so the queued reminder ran in a conversation that never received the skill. The ledger already knows which submits have not started (`cell_drawn` is false until the turn starts), so routing now treats the skill as not yet loaded while any skill-carrying prompt still waits.

**Generalizable rule:** Any state that says "the conversation now holds X" must be derived from prompts that started, not prompts that were submitted, because a queued prompt can still be removed, edited or refused.

## 2026-11-22 — A notice that asks a question in the composer steals the next answer

**Evidence:** commit 375da33c; test `a_changed_skill_never_takes_the_answer_meant_for_the_agent`.

**Mechanism:** The changed-skill check ran on the side of each routed prompt and printed a yes-or-no question while the agent's turn was streaming. The agent's own turn ends with an approval question, so the next "yes" answered the wrong question. Replacing the question with an explicit command (`/hivecode reinstall`) removes the ambiguity; nothing typed is read as an answer.

**Generalizable rule:** Never take a composer line as the answer to a question raised asynchronously while a model turn may also be asking one; give the action its own command instead.

## 2026-11-22 — A renamed profile is a new name to the gateway

**Evidence.** commit e7685c10, crates/talaria-core/src/profiles/mod.rs (follow_new_name, forget, the view() Progress guard).

**Mechanism.** a multiplexing Hermes gateway finds profiles by rescanning, so after a rename it has never served the new name, exactly as after a create. Only the create path scheduled follow-up list reads, so a renamed row read 'not discovered' indefinitely. Separately, in the narrow layout a new view() arm that came before the detail arm made the detail-first Enter invisible, so the next Enter opened another page without the user seeing the detail.

**Generalizable rule.** give every action that produces a name the gateway has not seen yet the same follow-up refreshes as a create, and when a status panel is added, check that it cannot take precedence over a view the user explicitly asked for, in both layouts.

## 2026-11-22 — A verb the client calls must be served on the socket it calls it on

**Evidence.** The workflow runner ended every finished agent's session with `session.close` (crates/talaria-workflow/src/hermes/port.rs `close_session`). At the pinned Hermes revision the session authority's `handlers()` table has no `session.close`, and the WebSocket legacy fallback refuses every `session.*` verb except six read-only ones, so each call got -32601. `durable.rs` discarded the result with `let _ =`. Both test gateways (`hermes/mock_wire.rs` and the runner test wire) answered `session.close` themselves, so the suite stayed green. The fix sends `session.detach {session_id, subscription_id, end_reason}`, which is canonical and is served on the session socket. Test: `runner_execute::a_finished_agent_session_is_ended_in_hermes`.

**Mechanism.** The contract crate already separates the two families (`methods::legacy::session_close` and `methods::canonical::session_detach`), but the port built the method name as a raw string, so nothing checked it. A fake gateway that answers every verb the client sends can only confirm the client against itself. Discarding the error then hid the problem at run time too.

**Generalizable rule.** Take method names from the contract's canonical module, make test gateways refuse what the real gateway refuses, and never drop the result of a cleanup call without at least one logged line.

## 2026-11-22 — A resume flag is an override only if the stored value is the default

**Evidence.** `talaria workflow resume` resolved its budget from its own flags, then from staffing.toml. The budget recorded in `manifest.json`'s roster snapshot was never read back, so a run started with `--budget-tokens 10` and resumed with no flag ran with no ceiling (`runner_execute::resume_without_a_budget_flag_keeps_the_run_budget`). Separately, a `budget_exhausted` run always opened a new execution, so reading its result with `resume --json` appended journal records. The fix falls back to the stored budget for each field, and replays a `budget_exhausted` run read-only when no budget flag is given (`reading_a_finished_run_with_resume_changes_nothing_in_its_folder`).

**Mechanism.** Values recorded at run start (budget, session model, seed) are the run's identity. Re-deriving them on resume from current configuration silently changes the run. The bug became reachable once a new non-completed end state (`budget_exhausted`) appeared and the skill told the model to resume such runs.

**Generalizable rule.** On resume, take every run-start setting from the run's own record and let only an explicit flag replace it. Whenever a new terminal state is added, decide whether resume replays it or re-executes it.

## 2026-11-22 — An application-level test of a selector yielding to a card does not cover the terminal screen's own guards

**Evidence.** crates/talaria-cli/src/run.rs (the `yield_scale` Cancel insertion in TuiScreen::input and the `prompts.is_none()` guard in draw); test crates/talaria-cli/tests/integration/effort_scale_card.rs; commit 5378c201.

**Mechanism.** choice::yield_to_card closes the /effort scale only when a new card appears after the scale opened. When /effort is typed before a card arrives, the composer keeps the keys (a card takes focus only from an empty composer), so Enter opens the scale with the card already up. Only the screen layer hides the scale and cancels it on the next input. The binary test reproduces this by typing the command, sending approval.request from the mock gateway, then pressing Enter. Removing either guard fails the test. A settled card leaves '→ answered elsewhere' in the transcript, so wait on that line rather than on the command text disappearing.

**Generalizable rule.** when an overlay can open while a card already holds focus, test the screen layer through the binary, because the app-level yield only sees transitions.

## 2026-11-22 — Record what a queued prompt told the model only once it cannot be taken back

**Evidence.** commit 0af9e517 (fix(hivecode): resend the session model after a dropped prompt and follow edits by submission id). See crates/talaria-core/src/queue/flow.rs note_dropped and crates/talaria-app/src/hivecode.rs retype_authoring. Mechanism, part 1: the 'Session model' pair was recorded at submit time. A reminder that was then removed from the queue or refused still updated the record, so the agent never heard about a /model switch. The queue now reports a dropped prompt that named a model (model_dropped, next to skill_dropped). The pair is forgotten while such a prompt still waits (model_waiting, next to skill_waiting). Mechanism, part 2: Hermes's replace_queued at the pinned revision admits an edit under a new submission id at the back of the queue. Matching building-block entries by typed text therefore picked the wrong one of two identical prompts. Entries now match by the row's input_id, take the new id and move to the back.

**Generalizable rule.** key per-prompt client state by submission id, never by text, and treat anything a queued prompt carried as unsent until its turn starts.

## 2026-11-22 — Chooser current-row matching must use the comparison Hermes applies, not exact text

**Evidence.** commit 3f3560ad. crates/talaria-core/src/settings/values.rs reads_as and is_choice; at Hermes 3b421578, agent/i18n.py resolve_language_id and agent/fast_mode.py parse_service_tier.

**Mechanism.** Hermes trims and lowercases service_tier, browser.engine, desktop.disable_gpu and personality words. For display.language it also maps _ to -, then checks the code, then the alias, then the base tag. The order matters because zh-TW is an alias for zh-hant, while zh-Hant-HK falls back to zh. Matching each row on its own checked base tags before aliases and marked the wrong row. Rule: work out which row Hermes reads once, in Hermes' own order, then compare that row with the candidate; never test each row on its own. Second entry, commit 0da61f7c: a key hint must name a key the current screen honours. A chooser types plain and Shift characters into its filter, so KeyChord::reaches_a_chooser applies the same test route_settings uses, and the hint picks the first chord that passes it.

## 2026-11-22 — A Hermes subscription belongs to one connection

**Evidence.** pinned Hermes gateway/session_authority.py lines 375-376 mint a new uuid4 subscription per connection actor, and session_controls.py detach refuses any id the connection does not hold; fixed in commit 406f1721 (crates/talaria-workflow/src/hermes/state.rs Reattached arm and port.rs close_session).

**Mechanism.** after a reconnect the hermes-client link resumes every tracked session and receives new subscription ids. The workflow wire dropped those ids, so detach named stale ones. The wire also never untracked ended sessions, so a reconnect resumed them, which at the pinned gateway cancels their pending close.

**Generalizable rule.** any per-connection id a gateway hands out must be refreshed on reattach, and any session the client ends must be untracked from the reconnecting link in the same step.

## 2026-11-22 — A Hermes schema select list is not the list the runtime reads

**Evidence:** The pinned Hermes schema (`_SCHEMA_OVERRIDES` in `hermes_cli/web_server_config.py`) offers `sandbox` and `function` for `terminal.modal_mode`, `default` and `custom` for `context.engine`, and `off`, `typing` and `fixed` for `human_delay.mode`. The readers accept something else:
- `_VALID_MODAL_MODES = {"auto", "direct", "managed"}` in `tools/tool_backend_helpers.py`;
- `"compressor"` or a plugin name, in the comment above `context.engine` in `hermes_cli/config_defaults.py`;
- `off`, `natural` and `custom` in `_human_delay_from_config` in `gateway/run_config_loaders.py`.

Talaria copied the schema lists, so a default value showed as "(not in the list)" and `/config terminal.modal_mode=direct` was refused. The fix is in `crates/talaria-core/src/settings/choices.rs` (the built-in table, with `SchemaList::Replace` for these three keys), `tools/contract-gen/config-choices.json` (the generated proof) and `crates/talaria-core/tests/integration/settings_choices.rs` (the parity tests).

**Mechanism:** The Hermes schema is hand-written per key, and nothing in Hermes checks it against the code that reads the value. `PUT /api/config` stores any value, so the client's chooser is the only gate. A wrong list blocks correct values and silently allows values the runtime falls back on. Most closed sets for plain-string keys exist only as Python literals or comments, with no route that serves them. So Talaria builds them in and proves each one from the pinned source: a module constant, the literals in one function, a config comment, or a desktop suggestion list. A parity test fails when a list and its proof disagree, and `replace_specs_still_differ_from_the_schema` fails when Hermes fixes its own list, so the replacement can be removed.

**Generalizable rule:** Before offering a value list from a schema, verify it against the code that reads the value, and keep a generated proof that fails when the two drift apart.

## 2026-11-22 — A view's hidden root row must not take keys, and its messages must expire

**Evidence:** commit 902ae775 (fix(workflows): keep the progress view usable after a fold, a reopen or a gateway broadcast). Changed code: crates/talaria-workflow/src/progress/live.rs (`repair_selection`, the `ProgressKey::Left` and `Up` handling, `tick`, `gateway`, `runner_check`), crates/talaria-app/src/workflow_progress.rs (`workflow_inbound`, `poll_run`) and crates/talaria-workflow/src/runner/execute.rs (gate journaling). Tests: progress_live.rs `left_never_collapses_the_run_row`, `footer_expires_after_five_seconds` and `session_less_and_foreign_events_never_touch_the_footer`; app.rs `closing_and_reopening_a_folded_view_lists_its_agents_and_logs_unknown_events`.

**Mechanism:** The tree's first node was the run, drawn as the header rather than as a row, yet it was the initial selection. Left collapsed it, `visible_nodes` returned only that node, and the empty-list text blamed a filter. Per-run view state outlived the overlay, so reopening showed the same empty list. Separately, the footer had a setter (`refuse`) and no expiry. The gateway handler wrote to the footer for any event type it did not draw, before checking that the event's session belonged to the run. Hermes sends broadcasts with `session_id: ""`, which the client decodes as `Some("")`, so broadcasts passed an `Option` check. Runner liveness was inferred from journal silence. The runner had to journal a heartbeat every second to stay "alive", and that heartbeat pushed real log lines out of the 50-line log. Probing the run lock (before reading the journal, so a runner's last record is never missed) made the heartbeat unnecessary.

**Generalizable rule:** Give every view message an expiry, never let a node that is not drawn as a row be selectable or collapsible, filter an event by its owner before you look at its type (an empty id counts as no owner), and read liveness from the lock the process holds rather than from how often it writes.

## 2026-11-22 — A selector that applies by replaying the typed command needs no new apply path

**Evidence:** commit 9e65afa5 (feat(effort): open bare /effort as a left/right scale). In crates/talaria-app/src/app/choice.rs, `scale_key` calls `super::local_effect(state, LocalAction::Effort, "<level> [--default]", "/effort …")` and then `local_effect(state, LocalAction::Ultracode, "on|off", "/ultracode …")`. The test crates/talaria-app/tests/integration/effort_scale.rs::the_save_switch_sends_what_typed_effort_default_sends compares two fresh application states: the mutation and the post-receipt effects from the selector equal those from typing `/effort high --default`.

**Mechanism:** the `/effort` scale only stages state: the selected level, an Ultracode flag and a save flag. On Enter it rebuilds the argument string the person would have typed and sends it through the same local-command dispatcher. So the mutation ledger, the busy-turn `config.set` fallback, the held-change notices, the saved-default write and the Ultracode skill check with its install offer all run unchanged, and no handler code had to move. Moving the /ultracode handler into a shared helper, as first planned, would have touched a block other lanes were editing in the same batch.

**Generalizable rule:** When an interactive control stands in for a typed command, apply it by sending that command's own argument string through the existing dispatcher, and test equality with the typed path, instead of factoring out or re-implementing the handler.

## 2026-11-22 — An answer accepted by Hermes is final; do not wait for the turn to end

**Evidence:** commits 4408ae8d (tests) and 12173bb6 (fix) on branch fb3/lane-4. The reducer arm is `Event::AnswerAccepted` in `crates/talaria-core/src/session/prompts.rs`. The terminal-level regression test is `a_reply_after_an_answered_prompt_reaches_scrollback_while_the_turn_runs` in `crates/talaria-tui/tests/integration/reply_commit.rs`. Hermes's `respond` in `gateway/session_pending_controls.py`, at the pinned commit, returns `resolved` only when the answer took effect, and it publishes `<kind>.settled` before it replies.

**Mechanism:** a prompt settled while a turn ran stayed unsealed, so that a late `already_resolved` reply could still rewrite its answer. Only the end of the turn sealed it. The final prefix stops at the first unsealed cell, so every reply, tool and thought after an answered question stayed in the live region. That region draws its last 15 rows, so older rows silently scrolled out of view for the rest of the turn, which can be many minutes. The respond reply that removes the uncertainty already arrived, but the client never passed it to the session. Sealing on that reply (`AnswerAccepted`) frees scrollback right away and keeps the correction path for answers that have no reply yet. A cap that drops rows must also say that it did, so the live tail's first row now counts the rows that are not in scrollback yet.

**Generalizable rule:** when a cell stays open only to allow a correction, close it on the first signal that rules the correction out, and never cut rows from view without saying how many and how to see them.

## 2026-11-22 — A routed prompt has two texts, and every screen path must pick the typed one

**Evidence:** commit a7c8fca3. In crates/talaria-core/src/session/reducer.rs, the routed submit arm stored the model text in `Submission.text`, while the plain path stored the display text. crates/talaria-core/src/queue/flow.rs then drew a queued prompt's cell from that field. crates/talaria-core/src/session/injected.rs `classify_user_row` treated the replayed `/talaria-workflows <request>` row (display kind `skill_invocation`) as typed text. Hermes `tui_gateway/session_history.py:360-363` at the pinned revision writes routed rows that way. Tests: crates/talaria-core/tests/integration/ultracode_screen.rs.

**Mechanism:** A routed prompt has a model text (the expanded skill, or a one-line reminder plus the typed text) and a display text (what was typed). The live cell took Hermes's `display`, which names the skill command. The queue, queue preview, rewind list and replay each read the model text through their own path. So the fix in one place (the live cell) left five other leaks. Because the model text carries recognisable markers (Hermes's skill header and request marker, or Talaria's own reminder line), one pure function, `ultracode::typed_text`, recovers the typed text from any of them without new state. Every screen-facing path now uses it.

**Generalizable rule:** When a client sends the model more than the person typed, make the hidden part recognisable from the text alone and filter it in one function that every screen path calls.

## 2026-11-22 — Another profile's model list must use that profile's own ticket

**Evidence:** commit e64001cc. `crates/talaria-app/src/model_roles.rs` (the LoadCatalog branch now calls `hermes_client::model_options`). The new tests are in `crates/talaria-app/tests/integration/model_roles_flow.rs`. The mock rule is in `crates/talaria-app/tests/support/mock_model.rs` (`handle_model_options`). The gateway rule is in Hermes `gateway/session_controls.py` (`_sibling_for` raises profile_mismatch unless the ticket is host-scoped). Hermes `hermes_cli/web_routers/models.py` serves GET /api/model/options and resolves no `profile` query to the native ticket's profile.

**Mechanism:** The model roles page did its REST reads and writes with a native-http ticket minted for the page's profile. It fetched only the route list over the foreground socket, adding `profile=<page profile>`. That socket's ticket is profile-scoped to the connected profile, so the gateway refused the call before the handler ran. The page then dropped the reason and drew an empty picker on all five tabs. The mock gateway answered any `profile`, so no test could see the refusal. A second defect only showed once the picker worked. Leaving a subagent direct endpoint writes the endpoint keys as "". Hermes keeps any key the file already named (`_explicit_config_paths` in `save_config`), so the read-back still holds them. A strict map comparison therefore kept the change "unapplied" forever.

**Generalizable rule:** A page that serves a profile other than the connection's sends every call on a client ticketed for that profile, never on the shared socket. The mock must refuse a foreign profile the way Hermes does, so a wrong transport fails in tests.

## 2026-11-22 — Code rows that wrap need a marker and a space-aware break, and a bare label is not a header

**Evidence:** crates/talaria-tui/src/markdown/render.rs (code block branch) and crates/talaria-tui/src/markdown/wrap.rs (`code`, `CONTINUATION`); tests in crates/talaria-tui/tests/markdown_snapshots.rs (`wide_code_line_breaks_at_a_space_in_the_last_third`, `wrapped_code_line_rejoins_to_the_original_text`); recorded view crates/talaria-tui/tests/snapshots/view_colours/syntax.json; commit 0a933eb0.

**Mechanism:** Code lines went through `wrap::hard`, which is the paragraph wrapper with every space treated as literal text. It cut a wide row at the width, ignored word boundaries, and started the remainder at column 0, so a column-aligned line lost its alignment and a word fragment sat alone on a row. The language label was a plain dim row, so with colour off (or dimming not visible) it read as stray text. The fix breaks after a space that falls in the last third of the row, else at the width. Continuation rows start with a dim "↪ " marker and the line's own indent. The label is now "label ─────" to the block's width. Dropping the markers from the rows gives back the exact source line. The row never exceeds the width, because the indent is capped so at least half the row stays for content.

**Generalizable rule:** When a renderer wraps preformatted text, mark every continuation row and keep the indent, so copied text stays recognisable as one line. Never signal structure (a label, a header) with style alone, because it must survive a no-colour terminal.

## 2026-11-22 — A dashboard route's selector is the ticket, and slash completion ignores its own scope

**Evidence:** Commit c5fced4c ("fix(settings): fetch per-profile lists into the /config choosers"); crates/talaria-app/src/settings.rs (SettingsService::choices, slash_choices); at the pinned Hermes commit 3b421578: hermes_cli/dashboard_auth/native_http.py:311, hermes_cli/web_server.py:344 and :489-494, tui_gateway/command_discovery.py:264-295.

**Mechanism:** A native-http ticket is redeemed on every /api path, and its profile's home is bound for the whole request. So GET /api/tools/terminal/backends, /api/dashboard/themes and /api/dashboard/plugins/hub already answer for the ticket's profile with no ?profile= selector. _require_token on the plugins hub route also accepts that principal. On the socket, complete.slash binds the session or profile scope only around the skill lookups. The completer that lists skins and personalities runs after that block closes, and the argument stage is cut to 30 items. So naming a profile there does not change which skins come back, and naming a foreign profile only risks a refusal.

**Generalizable rule:** Scope a per-profile REST read with the profile's own ticket rather than a selector, and before trusting an RPC's profile or session parameter, read where its `with scope` block ends.

## 2026-11-22 — Choose the quiet form when a row is written, because scrollback cannot fold later

**Evidence:** The commits 8eb07437 ('feat(reasoning): draw thinking as one line per block by default') and afb9a55c ('test(reasoning): pin thinking drawn as one line on the main screen'). Key code: `reasoning_collapses` and `ReasoningClock` in crates/talaria-tui/src/theme/cells.rs; `mark_unanswered_reasoning` in crates/talaria-core/src/session/cell.rs; the `CapturedCells::reasoning` builder in crates/talaria-cli/src/run.rs. Tests: `scrollback_reasoning_is_one_row_unless_full_or_the_only_output` and `a_turn_that_ends_in_reasoning_marks_it_unanswered`.

**Mechanism:** Inline history is the terminal's own scrollback, so a reasoning block cannot be folded after it is committed. Talaria therefore decides at commit time. A reasoning block becomes one line naming its length and the transcript key, unless it is its turn's only output. The session core marks that case before the block seals, in message.complete and when a snapshot is rebuilt, so the mark exists before the commit that draws it. The duration costs nothing: the screen already looks at every cell each frame, so it records the first frame that shows a block open and the first that shows it sealed. Blocks that arrive whole (end-of-turn reasoning, resumed history) have no time and fall back to the line count. The full form goes through the unchanged renderer, so 'full' stays the same as before. The redrawable transcript view keeps the full text, so Hermes is never asked to stop sending reasoning.

**Generalizable rule:** For anything written to native scrollback, decide its final form before the commit; mark what the decision needs in the domain core before the cell seals, and leave the full text to a view that can redraw.

## 2026-11-22 — A budget checked only at admission is not a ceiling

**Evidence:** the fix(workflows) commit on fb3/lane-5 that makes the token budget a ceiling. `crates/talaria-workflow/src/engine/runtime.rs` (the `agent()` admission check) and `src/schedule/scheduler.rs` (journal fold) were the only places spend met the budget. Hermes reports a turn's usage on its receipt only when the turn settles. A synthetic runner test (`token_budget_stops_running_agents_and_refuses_new_ones`) ran one agent streaming 1,000 tokens against a 500-token budget: with the old code its turn ran until the 12-second test timeout and was never stopped.

**Mechanism:** a workflow agent is a single Hermes turn. Every agent started in one `parallel()` passes admission at zero spend, and nothing counts its spend until it ends. The engine's refusal only queued a JavaScript rejection, so neither the journal nor the summary nor the view could see it. Hermes already publishes a cumulative `session.usage` frame after every model call, and the runner's port carried those frames on its agent feed — but the runner dropped the feed. Counting each session's latest reading minus what that session has already settled gives live spend without double counting. Interrupting admitted turns through the existing `port.stop` bounds overshoot to the model calls already in flight. Journaling `agent_refused` and a `stopped` call outcome makes each budget decision its own record.

**Generalizable rule:** a limit that is checked only when work starts, and fed only when work finishes, bounds how much work starts, not what it costs. Count from the stream the work already emits, enforce on running work, and journal every refusal as its own record.

## 2026-11-22 — A per-session switch keyed by Hermes's runtime id is lost on every reopen

**Evidence:** commit 5aa259b0. `crates/talaria-core/src/ultracode.rs` (`UltracodeState::adopt`, `rotate`, `take_saved`). `crates/talaria-app/src/app.rs` `opened_session` and the `session.info` handling in `link_event`. Tests: `ultracode_survives_return_from_another_session`, `ultracode_is_restored_after_a_restart`, `compaction_moves_ultracode_to_the_new_stored_id`.

**Mechanism:** Hermes creates a new runtime session id for every create and every fresh resume. It reuses the old id only while the session is still live. After a compaction it also moves the session to a new stored id and reports that id in `session.info`. Workflow mode was stored under the runtime id. It was copied only when the session being replaced had the same stored id, so a return from another session, a restart with `--resume`, or a compaction quietly turned it off. Separately, Hermes's background self-improvement review rewrites skills it has used. Talaria already computed `SkillState::Modified` but never told the user.

**Generalizable rule:** Key any client-side per-session setting by the stored session id, follow the stored-id changes Hermes reports, and announce the setting when a session opens.

## 2026-11-22 — A profile's rename and delete need Hermes's registry ticket, bound to that profile

**Evidence.** Commit a32dc6b9 ("feat(profiles): delete and rename a served profile from /profiles"). In the pinned Hermes source (commit 3b421578): `gateway/runtime_bootstrap.py` (the `_PURPOSE_CAPABILITIES` table and `TicketStore.mint`) and `hermes_cli/dashboard_auth/native_http.py` (`_redeem_http_ticket`, `_registry_target`, `_check_registry_scope`). In Talaria: `crates/hermes-client/src/profiles_api.rs` and the `delete_and_rename_use_a_registry_ticket_for_that_profile` test in `crates/talaria-app/tests/integration/profiles_service.rs`.

**Mechanism.** Hermes's profile routes refuse an ordinary `native-http` ticket for any profile write. `PATCH` and `DELETE /api/profiles/<name>` accept only a `native-profile-registry` ticket, and only one whose profile id is that profile's own home. The ticket comes from the same control socket request, `session-ticket`, that Talaria uses for every other ticket. `TicketStore.mint` makes one only for a profile the gateway serves, and `_check_registry_scope` refuses the home the gateway was started from. So a client can rename or delete only a served profile other than the gateway's own, and only on the gateway's machine. The delete route passes `yes=True`, so the client must ask for confirmation itself. A delete whose identity cleanup fails still answers 200, with `settlement_pending` and a `retry_command`. Separately, Talaria's REST client discarded a 5xx answer's `detail`, which hid Hermes's own explanation of a failed delete; the two new calls now keep it.

**Generalizable rule.** Before calling a Hermes write route, read which ticket purpose and which profile binding the pinned `native_http.py` demands for that exact method and path. The purpose names what may be done; the binding names the one home it may be done to.

## 2026-11-22 — A stored tool row is not the live cell, and the pinned gateway leaves out clarify results

**Evidence:** commits 966ea3ad (tests) and 17c8c757 (fix).
- `crates/talaria-app/src/rebuild.rs` (`same_tool_call`, plus the prompt filter in `recovered`).
- `crates/talaria-core/src/session/tool_view.rs` (`asked_questions`).
- `crates/talaria-tui/src/tool_cell.rs` (`push_questions`).
- Hermes v0.23.1, `tui_gateway/session_history.py`, `_history_to_messages`: a tool row gets `content` only for `write_file`, `patch` and `skill_manage`, while `args` is always sent.

**Mechanism:** A live tool cell gets four things from `tool.complete`: an outcome, a duration, a summary and the full result. The stored display row has none of them, and its `args` can differ from the live ones because the live args are bounded. A live question also adds a prompt cell that no stored row matches. Gap recovery compared cells with full `PartialEq`, so any session in which a tool ran failed the prefix check and reprinted up to 50 cells. Comparing the call's identity (`tool_id`, `name`), its on-screen subject, and its result (only when both sides hold one), and skipping prompt cells, keeps real differences visible without false reprints.

Separately, at the pinned revision a resumed clarify row carries its questions in `args` but no answers. The renderer therefore reads `responses` when present and falls back to the arguments.

**Generalizable rule:** Compare live state with a stored projection only on the fields the projection actually carries. Check the pinned gateway's projection function before assuming that a stored row holds a field.

## 2026-11-22 — A closed-set editor is a table row plus a proof recipe, and a write-only gate needs its own range check

**Evidence**
- Commits 1e0c052b (tests) and 09362d2f (implementation) on branch fb3/lane-2; `crates/talaria-core/src/settings/choices.rs` (`Pick::Many`, `Pick::Mixed`, `NumberSpec`), `crates/talaria-core/src/settings/state.rs` (`many_rows`, `stage_picks`, number nudging), `tools/contract-gen/contract_gen.py` (`CONFIG_CHOICE_SOURCES`).
- Generating the proof file failed at the first attempt for `display.status_bar.fields`: Hermes documents that list above the parent key `status_bar`, not above `fields`, so the recipe needed an explicit anchor line.
- A test in the same crate used `delegation.enabled` and `moa.enabled` as examples of read-only keys; neither exists in Hermes, and both turned editable once the rule was narrowed to the leaves the Model roles screen really writes.

**Mechanism**
Hermes types a list-of-values key as `list` or even `string`, so the schema alone cannot say a key is a multiple choice or takes a word-or-own-list; the built-in table gives each key its pick style, and the generated proof recipe ties every row to the pinned source or fails generation. A number's range lives in a code comment or a clamp function, not in the schema, so a second small table (`NumberSpec`) carries range, step, unit and the meaning of blank. Because `PUT /api/config` never checks values, the chooser and the parser are the only gates; the AI settings proposal validator (`check_value`) is a second, separate gate and has to learn each new editor kind or it quietly refuses or accepts the wrong values.

**Generalizable rule**
Whenever an editor kind is added, update every exhaustive `match` over the value kind, and the proposal validator, in the same change; and let Enter in a tick list keep the ticks rather than press the row under the cursor, so opening a list and pressing Enter can never clear it.

## 2026-11-22 — A scripted test wire turns one new gateway call into a different failure

**Evidence:** crates/talaria-workflow/src/hermes/mock_wire.rs, tests/integration/hermes_backend.rs (text_and_schema_calls_end_to_end failed after the runner began closing agent sessions); crates/talaria-workflow/src/journal/durable.rs (`finish_call`, `close_session`); crates/talaria-workflow/src/runner/execute.rs (`prepare`).

**Mechanism:** The scripted wire answers calls strictly in script order, and it removes the next step even when the method does not match. One extra `session.close` after the first agent therefore consumed the step meant for the second agent's `session.create`, and that agent failed with "script expected ..., received ...". Bookkeeping calls such as a close have to be answered outside the script, and must not go through the fake gateway's failure injection or call log. Separately, a model name typed into a script is only checked when its agent starts. Reading the literal `model`/`provider` pairs from the script and checking them against the frozen roster in `prepare`, before the run folder exists, turns that late failure into an exit 2 with the nearest known spelling.

**Generalizable rule:** When a runner gains a new best-effort gateway call, answer it in the test doubles outside their ordered scripts, and check every user-typed name against the roster before any work is spent.

## 2026-11-22 — A step indicator for a model-driven turn can be derived from its tool calls

**Evidence:** crates/talaria-core/src/ultracode/authoring.rs `progress`; crates/talaria-app/src/ultracode.rs `observe_authoring` and `authoring_view`; crates/talaria-cli/tests/integration/workflow_authoring.rs (shows the block through the binary, then measures zero bytes written by the idle screen).

**Mechanism:** Hermes sends no event that marks "the agent is now writing the workflow". Every `tool.start` frame, though, carries the tool's full arguments, so the turn's own cells already contain the signals. A write to a `.workflow` file or to the drafts folder means writing, and names the script. A read of that file, or a command that names it, means checking. An open clarify prompt means waiting. A `workflow run` command means running. So the step is a pure function over the cells that follow the routed prompt, recomputed for every view. The app keeps only three things per turn: where the prompt's cell starts, the wall-clock time it was sent (so a run found later can be matched to this turn), and when the turn started. That turn start time feeds the elapsed time and comes from the application clock, because a reducer reads no clock. The prompt's cell is found by its text, starting after the number of cells the session held at submit time. That copes with a prompt queued behind a running turn, whose cell is only drawn when its turn starts. The turn is only treated as running after `message.start`, because `SubmitCommand` leaves it idle until then. The elapsed counter wakes the screen only through a deadline that is set while the block is actually drawn, so an idle screen still schedules nothing.

**Generalizable rule:** Before adding a protocol signal to show progress, check whether the arguments already in the turn's tool cells show it, and keep any wall-clock wake tied to a section that is drawn on screen.

## 2026-11-22 — A streaming reply must commit its finished blocks, not wait to be final

**Evidence.** A reply holding a nine-row table and three paragraphs, followed by a clarify card,
showed only its last rows under the finished tool rows. The rest could not be scrolled to. There
were two causes. First, newer Hermes gateways send clarify.request without a tool.start first,
so the reply stayed unsealed behind the card (fixed in the reducer arm for approval.request and
clarify.request in crates/talaria-core/src/session/reducer.rs). Second,
crates/talaria-cli/src/run.rs drew an open reply as at most MAX_TAIL_ROWS (15) live rows, and a
cell reached scrollback only once it was final. The fix is
crates/talaria-tui/src/reply_commit.rs together with markdown::closed_blocks_len. The tests are
crates/talaria-tui/tests/integration/reply_commit.rs and
crates/talaria-cli/tests/integration/reply_scrollback.rs.

**Mechanism.** Inline history is append-only scrollback. Holding a growing cell in the live
region while capping that region (for resize safety) makes the cell "scroll under" the history
above it. A top-level Markdown block is safe to commit once the next block has started on a
complete line, or once a code fence has closed: later text cannot change it, apart from link
reference definitions. Rendering the committed part, one blank row and the rest gives exactly
the rows of one whole rendering, because top-level blocks are separated by a single blank row. A
partial line is not evidence that a block has closed, since an indented line can still continue
a list item. Once part of a reply is in scrollback, nothing can be inserted in front of it, so
late cells such as end-of-turn reasoning follow its rest. Cell ids are positions and repeat
across sessions, so a partly committed reply must be closed with a notice when the session state
is replaced.

**Generalizable rule.** In an inline terminal client, commit streamed content at stable
structural boundaries as soon as they close, and never hold an unbounded open cell behind a
capped live region. Prove the split by comparing split rows with whole rows for every content
shape.

## 2026-11-22 — A turn the gateway can no longer finish must be ended by the client

**Evidence.** The change is `fix(session): end the turn when the gateway loses the session or
the link gives up`. Before it, crates/talaria-app/src/app.rs handled LinkEvent::SessionGone by
setting `session_gone` and nothing else. The binary test
working_row_leaves_when_the_gateway_loses_the_session
(crates/talaria-cli/tests/integration/working_row.rs) showed '· This session no longer exists on
the gateway.' directly above '✻ Working · 5s · Esc to interrupt' and ' 1 working'. In the live
check the client kept writing about 700 bytes a second.

**Mechanism.** Every surface that waits on a turn is gated on `TurnState::Running`: the working
row and its 80 ms frames, the status bar's working count, the interrupt key, and running-tool
clocks. Only a `message.complete` from the gateway ends a turn. When the gateway forgets the
session, or the link gives up (LinkState::Failed), that event can never arrive, so the turn
stays Running forever. SessionState::abandon_turn now seals what streamed, marks running tools
unfinished and leaves the turn Idle. It uses Idle rather than Finished, so no "turn ended"
notification fires. The app calls it on SessionGone and on Failed, but not on Reconnecting,
because the gateway may still be running the turn then.

**Generalizable rule.** If only the server can end a state, the client must also end it on every
final link outcome (gone, failed). Do this in the app state, not the view, so every gated
surface clears together.

## 2026-11-22 — Derive a key hint from the routing predicate, not from a list of surfaces

**Evidence.** The changes are `fix(tui): offer Esc on the working row only when it interrupts,
and keep the composer on a short screen` and `fix(tui): drop the working row's Esc hint while
the menu bar is focused`. working_row_offers_esc_only_when_esc_interrupts failed with 'the row
offered Esc with history search open'. The first version of the fix kept its own list of
surfaces and missed the focused menu bar. A review then found 'the row offered Esc with the menu
bar focused' while Esc closed the menu and sent no interrupt.

**Mechanism.** The working row printed 'Esc to interrupt' whenever a turn ran. Meanwhile
handle_key in crates/talaria-cli/src/run.rs gave Esc first to the menu bar, the selector,
history search, the palette, the mention list, the queue and other surfaces.
TuiScreen::interrupt_reaches_turn is now built from named predicates: menu_takes_keys,
selector_takes_keys, queue_takes_keys, mention_list_open and confirmation_takes_keys. The
routing calls the same predicates. The menu was missed because its routing branch tested the raw
field `menu_focused` inline instead of calling a named predicate, so nothing tied it to the
hint.

**Generalizable rule.** A hint that names a key must be computed from the same predicate the key
router uses. Give every routing branch a named predicate, because an inline condition in the
router is easy to leave out of the hint.

## 2026-11-22 — Live-region extras must fit with every section that takes rows first

**Evidence.** The changes are `fix(tui): offer Esc on the working row only when it interrupts,
and keep the composer on a short screen` and `fix(tui): count the automation rows before showing
the theme sample`. theme_sample_never_pushes_the_composer_off_a_short_screen at 16x60 showed
only the composer's top border under the theme sample. After the first fix, the same test at
20x80 with fast mode on showed the composer directly above 'Sample of the selected look', with
no working row.

**Mechanism.** LiveView::layout gives rows to the later sections first and squeezes the earlier
ones. The sample, the selector, the voice partial line, the automation rows and the status bar
all sit after the working row. The first fit check summed only some of them, so a one-row
automation line such as '⚡ fast mode' was enough to push the working row off. The check now sums
every section after the working row.

**Generalizable rule.** Before adding a decorative section, check its fit against every section
the layout serves before the protected one, not against a hand-picked subset.

## 2026-11-22 — A selector that writes to the profile must close before the connection changes

**Evidence.** The change is `fix(appearance): close the /skin selector and finish its writes
before a switch`. `choice::before_switch` in crates/talaria-app/src/app/choice.rs is called from
the public `update` in crates/talaria-app/src/app.rs. The tests are
`a_switch_closes_the_skin_selector_and_waits_for_the_restore` and
`connect_puts_the_previewed_skin_back_before_it_starts_on_another_profile`.

**Mechanism.** A /skin preview can only be shown by writing the Hermes profile's skin, and Esc
or quitting writes the original back. The selector state did not record which connection it
belonged to, and six separate paths start a switch: /resume, the session picker, the fleet view,
a cron run, a workflow run and the /profiles connect. Guarding each path would miss the next
one. Checking the effects that leave `update` catches every path: if a switch is among them, the
selector closes first. If a skin write is in flight, the switch is held on the preview and
released when no write is in flight, so writes to one profile cannot interleave with the move to
another.

**Generalizable rule.** When transient UI state writes to a remote resource, bind it to the
connection it opened on, and close it at the single point where a switch leaves the reducer, not
at each caller that can start one.

## 2026-11-22 — Scrollback needs its own theme while a preview shows

**Evidence.** The change is `fix(theme): commit scrollback rows in the theme in force during a
/theme preview`. `InForce` in crates/talaria-cli/src/run.rs; the test
`rows_committed_during_a_theme_preview_keep_the_theme_in_force`.

**Mechanism.** In the inline layout, rows committed to the terminal's scrollback are never
redrawn. With one theme field, anything committed during a /theme preview, including a cell
whose theme was captured when it started, kept the previewed colours, and Esc could not restore
them. The terminal client now keeps the theme in force beside the theme it shows. The theme in
force changes only when no preview is showing, and every commit path uses it.

**Generalizable rule.** Any temporary look in an inline terminal client must stay out of
whatever is written to scrollback; keep the committed style separate from the displayed style.

## 2026-11-22 — A watch that matches by profile cannot end itself when a run ends

**Evidence.** The change is `fix(ultracode): keep the run watch alive until its own run can be
announced`, crates/talaria-app/src/ultracode.rs (`RunWatch`, `UltracodeService::arm`,
`UltracodeService::on_runs`). The regression test
another_run_ending_first_does_not_end_the_watch in
crates/talaria-app/tests/integration/ultracode_app.rs starts and ends a run named run-other on
profile fixture, then starts run-0002. Before the fix the watch was already gone, so run-0002
was never announced.

**Mechanism.** The Ultracode watch has no identifier that ties a run folder to the prompt that
asked for it. It matches runs by profile and start time. So "every run I have seen has ended"
says nothing about whether *this* session's run has started: the run it saw may belong to
another window or to a hand-started `talaria workflow run`. Deleting the watch on that signal
silently dropped the real run's start notice, its dock line and its Alt+W target. Re-arming also
kept the first prompt's start time and its finished runs, so earlier runs leaked into a later
prompt's window.

**Generalizable rule.** When a watcher cannot tell its own events from look-alikes, end it on a
bound it owns (time since the last arm, extended while something it saw is still active), never
on the state of something it merely matched; and make re-arming reset the window while keeping
anything still in flight.

## 2026-11-22 — Document a matcher's false positives where you document what it matches

**Evidence.** The change is `docs(workflows): say a run started elsewhere can become Alt+W's
target`, docs/workflows/ultracode.md. The test
run_started_by_hand_inside_the_hour_is_announced_and_tracked in
crates/talaria-app/tests/integration/ultracode_app.rs shows that a run started by hand thirty
minutes after this session's run ended is announced and becomes Alt+W's target. The change is
`docs(workflows): say which run Alt+W opens` had told readers that such a run is reached only
through the run list.

**Mechanism.** The guide described the watch by what it is meant to match (the run a routed
prompt started) instead of by how it really matches (profile and start time). Lengthening the
watch's life to an hour made that gap wider, and the guide still described the intended
behaviour, not the real one.

**Generalizable rule.** When a feature matches by heuristic, describe it in the docs by its
matching rule and the look-alikes that rule admits, and recheck that text whenever the matching
window changes.

## 2026-11-22 — Hermes lists a model only for the default profile; describe the rest in the background

**Evidence.** On the /profiles screen the model column showed "-" for every row except
`default`. The `profiles.list` reply carries `model: ""` and `provider: ""` for every
non-default profile. `profiles.describe` for one profile returns `model_default` and
`model_provider`. Fix: `fix(profiles): read each served profile's model in the background`,
`ProfilesState::queue_models` and `read_next_model` in crates/talaria-core/src/profiles/mod.rs.
Test: `served_rows_without_a_listed_model_are_described_in_the_background` in
crates/talaria-core/tests/integration/profiles_state.rs.

**Mechanism.** The screen copied a description's model into its row only for the selected
profile, so a column meant for comparing profiles depended on the user visiting every row. A
background queue now describes each served row that has no listed model, one request at a time.
It waits until nothing else is in flight, so the selection's own describe goes first. Results
land in the same descriptions cache the selection reads, so a later selection sends nothing. The
background path must not drive anything the user's own reads drive. `described()` used to open
the detail panel whenever nothing was being read; it now does so only for the selected profile.
A per-opening failure set stops a refresh from retrying rows that already failed.

**Generalizable rule.** When a list reply omits a field that a per-item call returns, fill it
with a bounded background queue that writes into the per-item cache. Gate every side effect of
that per-item answer (panels, notices, selection) on whether the user asked for it.

## 2026-11-22 — A background sender must not reuse the foreground sender's housekeeping

**Evidence.** After `fix(profiles): read each served profile's model in the background`,
selecting a parked profile while a background model read finished inside the 150 ms selection
settle window left the detail panel on "Model: reading..." for good. `read_next_model` called
`describe()`, and `describe()` begins by deleting every pending `Timer::Describe`, so the
selection's tick found no timer and sent nothing. A parked row is never queued in the
background, so nothing else read it. Fix: `fix(profiles): keep the selection's pending describe
when a background model read starts` adds `send_describe` in
crates/talaria-core/src/profiles/mod.rs; test
`a_background_read_keeps_the_selections_pending_describe` in
crates/talaria-core/tests/integration/profiles_state.rs.

**Mechanism.** `describe()` was written for the selection. Clearing older selection timers there
is correct, because a new selection describe supersedes them. When the background queue reused
it, that cleanup cancelled the user's own pending request. The send step (record the request,
emit the effect) is shared; the timer cleanup belongs to the foreground caller only.

**Generalizable rule.** When a background task reuses a function written for a user action,
split out the bare send step and call only that. Any cancel-the-previous cleanup in the
user-action path will otherwise cancel the user's own pending work.

## 2026-11-22 — Key hints are built from the keymap, passed into the core as plain labels

**Evidence.** The /profiles header hints and the detail panel's "Keys:" line were string
literals. A rebound `profiles_models` or `profiles_connect` left them naming the old key, and
the same action was "describe" in one place and "description" in the other. Fix: `fix(profiles):
build the key hints from the keys the user bound`. Pieces: `KeyLabels` and
`ProfilesState::set_key_labels` in talaria-core, `talaria_tui::profiles::key_labels`, and
`Screen::profiles_key_labels` called from `sync_models`. Tests: `key_hints_name_the_bound_keys`,
`hint_labels_follow_the_keymap` and `profiles_hints_use_the_terminal_key_labels`.

**Mechanism.** talaria-core cannot import talaria-tui's `KeyMap`, so the core held its own copy
of the hint text, and that copy drifted. The terminal side now turns its keymap into a struct of
optional label strings, and core builds every hint from that one source. An action with no
binding drops out of the hint.

**Generalizable rule.** Any hint that names a key must come from the live keymap. When the code
that writes the hint cannot see the keymap, pass in plain labels (a `None` label means unbound)
rather than copying the defaults into the hint text.

## 2026-11-22 — Text the app commits as plain lines needs the same word wrap as cells

**Evidence.** The change is `fix(history): word-wrap the notice lines the app commits as plain
text`. Before it, crates/talaria-tui/tests/integration/history_text.rs
a_committed_notice_line_breaks_between_words_under_a_hanging_indent printed a row ending "this
profile nex" followed by a row starting "t time: talaria --profile example". The fix is
history::committed_text_rows, called from TuiScreen::commit_lines in
crates/talaria-cli/src/run.rs.

**Mechanism.** Scrollback has two ways in. Cells go through CellLines renderers, which now
word-wrap prompts and notices with history::prefixed_wrapped. Plain strings from
AppEffect::CommitLines, such as the connect, switch and branch notices, went straight to
Terminal::commit_lines, whose wrap_lines breaks by grapheme. A fix applied only to the cell
renderers left the second way untouched. The same notice text then wrapped well as a cell and
badly as a committed line. The plain-line path cannot word-wrap every line, because it also
carries preformatted output. The safe rule wraps only lines that overflow. It leaves alone any
line with leading whitespace, an indented line under the marker, box-drawing characters or
control characters.

**Generalizable rule.** When a rendering fix targets one path into scrollback, list every path
that writes there (cells, plain committed lines, context blocks, workspace replays) and either
cover each one or state why it is exempt.

## 2026-11-22 — A snapshot resets the reducer's live maps but not the turn it lands in

**Evidence.** The change is `fix(session): mark end-of-turn reasoning as the latest step after a
mid-turn resume`. Before it, crates/talaria-core/tests/integration/session_snapshot.rs
end_of_turn_reasoning_after_a_resume_mid_tool_turn_is_the_latest_step printed left: [("why it is
done", false)].

**Mechanism.** SessionState::from_snapshot rebuilds cells but leaves live bookkeeping empty: the
tools map is empty, and turn_start points after the snapshot's cells. A turn that was running
when the snapshot was taken therefore has its earlier cells before turn_start, and none of its
tools in the map. Any end-of-turn decision that reads only the live maps, or only cells after
turn_start, sees nothing for that turn. The fix records that the snapshot showed a running turn
(resumed_running, cleared by begin_turn). It also looks back to the cell that started the turn
(Cell::starts_turn, the shared rule from `fix(fleet): start the peek at a turn Hermes started,
not the prompt before it`).

**Generalizable rule.** Every reducer rule that asks "did this turn already do X" needs a test
that starts from a running snapshot, not only one that starts from message.start.

## 2026-11-21 — A replaced link still reports its own closing, and the loop cannot tell links apart

**Evidence.** Live check on Hermes 0.23.3: after the new profile connect from `/profiles`, and
equally after the older switch to another profile's session from `/resume`, the notice said the
new session was open but the status line read `disconnected │ … │ approvals: unknown` for good,
and "Talaria could not read the approval setting: Talaria is not connected to Hermes" printed
twice. `install_session` in `crates/talaria-app/src/app.rs` replaces the link and emits
`AppEffect::CloseLink(old)`. The fix is `forward_link_events` and `AppState::link_epoch` in the
same file, used by `forward_events` in `crates/talaria-app/src/switch.rs`; the test is
`a_replaced_link_stops_forwarding_and_the_new_link_keeps_forwarding`.

**Mechanism.** Every link has a task that forwards its events to the loop as
`AppMessage::Link(event)`, and the event carries nothing that says which link it came from.
Closing the old link makes it report `LinkState::Closed`, which the loop applied to the new
connection: `link_state` became closed and every service was told the connection was gone. Each
forwarder now holds the link count it was started for and stops passing events on once a later
link is installed. A server request still queued on the replaced link is released, not dropped,
because dropping its responder refuses the prompt for every other viewer of that session.

A second gap showed once that was fixed: the approval setting still read as unknown. Start-up
(`install`) bound the Hermes command channel, the approval settings, workspace changes, the
provider list and the model picker to the first link's client, once. `install_session`, which a
switch runs, replaced only the session service, so every other service kept calling the closed
link. `bind_link_services` is now the one place that binds them, run by start-up and, through
`AppEffect::BindLinkServices`, by a switch that opened a new link.
`other_profile_switch_opens_a_new_link_first` in
`crates/talaria-app/tests/integration/switch_flow.rs` fails without it with the exact notice
seen live. The status bar also names a profile other than `default` (`Segment::Profile`), since
nothing on screen said which profile prompts went to.

**Generalizable rule.** When a second instance of a resource can exist during a hand-over, tag
its events with the instance they came from, or stop the old instance's forwarder before closing
it; an untagged "closed" event will be taken for the survivor's. And bind everything that holds
the resource in one function that both the first set-up and the hand-over call; a hand-over
written as "replace the main handle" leaves the other holders on the old one.

## 2026-11-21 — Reasoning reported at the end of a turn can be commentary the reader already saw

**Evidence.** Live check with a model that writes a line of commentary before each tool call:
the turn printed "Found the file — I'll grab that first word.", ran the tool, then printed the
same sentence again under `∴ thinking (latest step)` before the answer. The fix is
`shown_as_commentary` in `crates/talaria-core/src/session/reducer.rs`; the test is
`completion_reasoning_that_repeats_this_turns_commentary_is_not_drawn_again` in
`crates/talaria-core/tests/integration/session_rules.rs`.

**Mechanism.** When reasoning does not stream, `message.complete` carries the last step's
reasoning, and `complete()` draws it as a block before the reply. For this model that field held
the commentary text, which had already streamed as a reply segment and been sealed when the tool
started. The block is now skipped when a reply cell of the same turn (from `turn_start`) has the
same text after trimming.

**Generalizable rule.** Before drawing a late summary of a turn, compare it with what the turn
has already shown; a provider's "reasoning" field is not guaranteed to be new text.

## 2026-11-21 — A timed animation in an event-driven loop must anchor its wake to the last frame

**Evidence.** The change is `feat(tui): show a sweeping working row above the composer while a
turn runs`. The wake schedule is `ActivityClock::next_wake` in
crates/talaria-tui/src/activity.rs. The regression tests are
`clock_animates_only_while_the_row_shows` and `idle_clock_schedules_nothing` in
crates/talaria-tui/tests/integration/activity_line.rs, and
`activity_sweep_frame_writes_only_changed_cells` in
crates/talaria-tui/tests/integration/live_region.rs. That test measured one 80 ms sweep frame at
304 bytes for an 80-column row, with 0 bytes for an idle or same-moment redraw.

**Mechanism.** The app loop recomputes `Screen::next_wake(now)` on every pass, including passes
woken by gateway messages. A deadline written as `now + frame` therefore moves forward each time
a message arrives, and during a fast stream it never falls due. A deadline written as `last
frame drawn + frame` stays fixed, so the animation advances at its own rate whatever wakes the
loop. Two more rules keep the idle budget at zero. First, the clock forgets "shown" at the start
of every draw, so any early overlay return counts as not shown without extra code. Second, the
status-command refresh policy rate-limits itself (a 1 s minimum gap and its configured
interval), so extra wakes cost one cheap check, not a process start.

**Generalizable rule.** Anchor a repeating frame deadline to the last frame drawn, not to the
moment the deadline is computed, and clear the "on screen" flag at the start of each draw so
that only a frame that really drew the animation schedules the next one.

## 2026-11-21 — A mode that silently skips input needs a notice at the skip, not only at the toggle

**Evidence.** The change is `feat(ultracode): show when Ultracode routes, skips and runs, and
open a run with Alt+W`. The core of it is talaria_core::ultracode::bypass and notice::bypassed,
called in the submit wrapper in crates/talaria-app/src/app.rs. The run watch is
UltracodeService::arm / scan_due / on_runs in crates/talaria-app/src/ultracode.rs. The flag
carry is in branched() and opened_session() in crates/talaria-app/src/app.rs.

**Mechanism.** Ultracode routes plain prompts only. Slash commands are dispatched before the
routing check, so a task typed as "/goal <text>" bypassed the mode with nothing on screen. The
only sign the mode existed was a status word, and that word had the lowest keep-priority, so a
narrow bar dropped it first. The on/off flag was also keyed by runtime session id, and /branch
(and a reconnect that reopens the same stored session) returns a new runtime id, so the flag
silently went off. The fix has four parts:
- Notices at each decision point: routed, skipped, run started, run ended.
- A cheap local poll of the runs folder that matches runs by profile and start time.
- A higher keep-priority for the status segment while a run is active.
- Copying the flag across the id change, with stored-session identity as the key for reconnects.

**Generalizable rule.** when a per-session mode can be bypassed or reset by another path, print
a one-line notice at the bypass or reset itself, and key the state by the identity that survives
the path, not by the transport id.

## 2026-11-21 — A placeholder provider's warning is a setup hint, not a partial catalogue

**Evidence.** The change is `fix(models): show real route facts in the model picker and tidy its
layout`. The old banner was built in `crates/talaria-core/src/models/pick.rs` `rebuild()`, which
took the first `warning` from any provider in the `model.options` reply and printed "Partial
catalogue: …; remaining availability unknown". Talaria asks for unconfigured providers too
(`include_unconfigured=true`). Hermes then adds a placeholder row for each one whose `warning`
reads like "run `hermes model` to configure (oauth_device_code)". The test
`setup_hints_from_unconfigured_providers_are_not_a_partial_catalogue` in
`crates/talaria-core/tests/integration/model_browse.rs` pins the fix. Separately, the
`session.info` event already carried `reasoning_effort_wire`, but `adopt_model` kept only model,
provider and effort. That is why Details printed "Applied: unknown" and "Context: unknown" as
fixed text. A live check against Hermes 0.23.3 then showed the first version of the fix still
printed no Context line: it read `usage.context_max` from `session.info`, a shape no recorded
frame has. The recordings under `fixtures/frames/` carry the context size as a top-level
`context_length` on `session.info`, and as `usage.context_max` on `session.usage` and
`message.complete`; `context_size_is_read_from_every_event_shape_hermes_sends` pins all three.

**Mechanism.** A field's meaning depends on the row that carries it. On an authenticated
provider, `warning` is a real note about the catalogue. On a placeholder row it is setup advice
for a provider the user has not configured. Treating the first `warning` anywhere as
catalogue-wide made a false banner appear on any machine with one unconfigured sign-in provider.
The fix shows no banner for either kind: a configured provider's warning is a Warning line in
the details of that provider's own rows, and a setup hint is a Setup line on the Needs setup
row. (A banner that named the provider was tried first; on a real catalogue it sat above every
row and read as a note about the selected model.) Facts about the route in use are stored with
the requested effort they answered so they never go stale after Left/Right or a model switch. A copy
of the picker view in `crates/talaria-cli/src/run.rs` (`ModelOverlay`) also has to carry any new
view field, or the terminal silently drops it.

**Generalizable rule.** Before you summarise a gateway field across a list, check which rows set
it and what it means on each kind of row. Take an event's field shape from a recorded frame, not
from the field's name on another event. Also trace every copy of a view struct between the
reducer and the screen.

## 2026-11-21 — A skin preview has to write the profile's skin, so it needs a rest delay, one write at a time and a restore on exit

**Evidence.** The change is `feat(appearance): open a previewing selector after /theme and
/skin`.
- `crates/talaria-app/src/app/choice.rs`: the functions `rested`, `skin_set` and
  `restore_on_exit`.
- `crates/talaria-app/src/appearance.rs`: `preview_skin` and `skin_choices`.
- Tests in `crates/talaria-app/tests/integration/appearance_choice.rs`:
  `skin_preview_sets_only_after_selection_rests_and_escape_restores` and
  `quit_during_skin_preview_restores_original`.

**Mechanism.** Hermes's only skin method is `config.set` with key `skin`. It writes the
profile's `display.skin` and broadcasts `skin.changed` to every client. `runtime.describe` takes
no parameters and returns only the active skin. So a live preview of a skin can only work by
making that skin the profile's skin.

The selector makes this safe with four rules:
- Every move bumps a timer generation, and only the newest timer may write, after 300 ms of
  rest.
- Only one write is in flight. Enter or Esc pressed during a write is deferred until that write
  answers, so a late preview can never land after the restore or the kept skin.
- Esc writes the original configured value back. The quit path awaits the same write, with a
  2-second limit, after the event loop stops.
- Theme previews need none of this: they are an in-memory override that
  `AppearanceService::view()` prefers.

A second detail: two `send_later` tasks started by one command finish in no fixed order. The
`/skin` report and the list fetch now run in one task, so the report always prints before the
selector opens.

**Generalizable rule.** When a preview can only be shown by writing shared state, allow one
write at a time, write only the newest resting selection, and put the original back on every
exit path, quitting included.

## 2026-11-21 — A session-switch notice committed before the replay is buried by it

**Evidence.** crates/talaria-app/src/app.rs (branched, switched, install_session,
opened_session) and crates/talaria-app/src/switch.rs (branch_notice); tests
branch_switches_into_the_child_and_adopts_its_fences, branch_name_is_not_sent_as_a_prompt,
same_profile_switch_opens_first_then_lets_go. A user typed "/branch some synthetic text" and
reported that nothing seemed to happen.

**Mechanism.** branched() and switched() committed their confirmation line first and only then
installed the new session, whose opened_session commits a "Resumed" header and up to 50 replayed
cells (RESUME_HISTORY_CELLS). A branch copies the history the user was already looking at, so
the screen looked unchanged and the one confirmation line sat far above the fold. The notice
also never said that Hermes takes the text after /branch as the new session's name, so the text
appeared to vanish. opened_session already has a notice slot that commits after the replay (the
/new path used it); install_session passed None. The fix routes the notice through
install_session into that slot. Screen-order bugs are invisible to tests that read committed
lines and cells as two separate lists, so the test drive now also records one ordered log of
both.

**Generalizable rule.** A notice about entering a session goes through opened_session's notice
slot so it lands after the replay; and a test about what is on screen must read one ordered log,
not separate line and cell lists.

## 2026-11-21 — Record history when a line runs, not when Enter is pressed

**Evidence.** The change is `fix(composer): save the slash command that ran and keep Up walking
history`.
- crates/talaria-cli/src/run.rs: `palette_submit` and `record_ran_line`.
- crates/talaria-app/src/app.rs: `follow()` emits `AppEffect::RecordSubmit`.
- crates/talaria-core/src/commands/palette.rs: `PaletteInput::Recalled`.
- Tests: palette_routing.rs `picked_command_is_recorded_as_the_line_that_ran` and run.rs
  `up_arrow_walks_through_recalled_slash_commands`.
- Before the fix, a synthetic history held "/" one second before "/compact", and nothing at all
  for "/profiles" picked from the list.

**Mechanism.**
- The terminal saved the composer's draft on every Enter, before the app gave that Enter to the
  open slash list. The list then ran a different line (picking "/profiles" from "/"), completed
  to "/name ", or ran nothing. So history got the keystroke's text, never the command that ran.
- Separately, a recalled "/..." entry reached the list as an ordinary edit. The list opened and
  took Up and Down, so history browsing stopped at the first slash entry.
- Now the app reports the line that ran (RecordSubmit, before the submit so UnrecordSubmit can
  still take it back). A recalled entry closes the list the way Esc does until the text is
  edited.

**Generalizable rule.** Record user history at the point where the program knows what actually
ran, and treat recalled text as distinct from typed text in every consumer that reacts to
drafts.

## 2026-11-21 — Subagent list labels hid the only word that differed

**Evidence.** A synthetic fan-out of ten subagents whose goals all read "Run and test the
`<name>` demonstration of the sample tool, then report the result." showed ten rows ending
"…demonstration of the sample tool, t…". The goal column took whatever width was left after
fixed columns, then tail-cut. Hermes also relays one subagent.progress event per five tool calls
with text "🔀 [set 1 · 3/10] terminal, read_file" (tools/delegate_tool_progress.py, `_flush`),
which as the newest activity line replaced the readable tool line, and it cuts subagent.complete
summaries to 500 characters (`summary[:500]`), so a JSON reply arrives as broken JSON whose
first line is "{". Fixed in crates/talaria-tui/src/subagents/{labels,panel,dock}.rs; tests in
crates/talaria-tui/tests/integration/subagent_view.rs.

**Mechanism.** A tail cut keeps the start of the text, but in a fan-out the start is the part
every goal shares. Finding the common prefix and suffix on grapheme clusters, trimming both back
to whitespace so no word is split, and showing the shared text once as a caption keeps the
differing word on each row; if the shared text is short, or any label would be empty, the full
goals stay. Progress text built from tool names repeats events already received, so the activity
cell prefers the newest non-batch entry. A truncated JSON reply cannot be parsed whole, so the
finished strip scans for top-level keys by tracking string and bracket depth, then reads one
value with serde_json's streaming deserializer.

**Generalizable rule.** When a list cuts text from the right, check whether the rows share their
opening; show shared text once and cut only the part that differs, and never parse or preview a
length-capped payload as if it were whole.

## 2026-11-21 — A queue row's text is not proof the person typed it

**Evidence.** The change is `fix(session): draw Hermes-written turns as one notice, not a
prompt`. The live path runs through crates/talaria-core/src/session/reducer.rs (message.start)
into crates/talaria-core/src/queue/flow.rs (start_cell). The resume path is
crates/talaria-core/src/session/snapshot.rs. The shared rule is
crates/talaria-core/src/session/injected.rs (classify_user_row). The test
crates/talaria-core/tests/integration/injected_messages.rs::automation_message_start_keeps_body_and_draws_no_user_cell
first failed with a notice followed by a "> [ASYNC DELEGATION BATCH COMPLETE …]" prompt.

**Mechanism.** Hermes's pending-admission row carries text but no kind. Talaria treated any
queued admission it had seen as a prompt someone typed, so a turn Hermes injected (returned
subagent results) drew its whole model-facing text as a user prompt. That prompt appeared right
after the notice that message.start had already drawn from display_text. The marker that says
"Hermes wrote this" lives on message.start (display_kind, display_text, text) and on snapshot
rows (display_kind, display_metadata.display_text), never on the queue row. Hermes publishes
message.start before the pending fan-out, so marking the admission as drawn at start also
silences the later "started" fan-out. Two of Hermes's injected texts carry no kind at all, the
goal continuation (live) and the tool-call limit nudge, so they can only be recognised by their
exact text.

**Generalizable rule.** Decide who authored a transcript row from the producer's own authorship
marker, and run live and replayed rows through one classifier, never two.

## 2026-11-21 — A page opened for one profile should close when the connection moves, not when its profile differs from the connected one

**Evidence.** The change is `feat(profiles): configure a profile's models and connect to it from
/profiles`. See `crates/talaria-app/src/app.rs`: `open_model_roles_for`, the
`model_roles_connection` field, the view filter in `AppState::view`, and the guard in
`model_roles_input`. The test
`profiles_action_tests::models_page_opened_for_another_profile_stays_open_and_returns_to_profiles`
covers it.

**Mechanism.** The /models page closed itself, and was hidden from the view, whenever
`model_roles_profile != state.profile`. That one comparison did two jobs. It noticed that the
connection had moved, and it assumed the page always belonged to the connected profile. The
service under the page was already safe for any served profile: REST went through a ticket
scoped to that profile, and `model.options` was sent with `profile=<name>`. Once /profiles
opened the page for a profile Talaria was not connected to, that guard closed the page on its
first reply. The fix records the profile that was connected when the page opened, and compares
that with `state.profile`.

**Generalizable rule.** When a screen guards against "the connection moved", compare against the
connection recorded when the screen opened, never against the screen's own subject.

## 2026-11-21 — A gateway reply with a bare Infinity is repaired, and an unreadable reply fails its call at once

**Evidence.** `crates/hermes-client/src/rpc.rs` (`parse_frame`, `repair_non_finite`,
`recover_reply_id`), `crates/hermes-client/src/channel.rs` (`decode_frame`,
`ChannelState::on_frame` malformed branch), `crates/hermes-client/src/connect.rs`
(`read_frame`); tests `reply_with_non_finite_number_completes_with_null` and
`unreadable_reply_with_known_id_fails_fast` in
`crates/hermes-client/tests/integration/channel.rs`. Before the change both tests hung to the 5
second guard.

**Mechanism.** The gateway encodes frames with Python `json.dumps` and its default
`allow_nan=True`, so a float infinity (for example an unquoted `digits_digits_hex` session id
that a YAML 1.1 reader reads as a float with an overflowing exponent) is written as a bare
`Infinity`, which is not JSON. Talaria parsed strictly, classified the frame as not JSON,
counted it and never looked at the pending call table, so the call waited for its deadline and
the user only saw a timeout. The fix has two layers: one repair pass on the failure path only
(bare tokens outside strings, in value position, followed by a delimiter, become `null`), and a
safety net that recovers a top-level integer id from any still unreadable frame and completes
that pending call with a bad-result error immediately.

**Generalizable rule.** Never let an undecodable reply leave its call pending: parse tolerantly
at the edge, and when a frame still cannot be read, fail the call it names right away instead of
waiting for the timeout.

## 2026-11-21 — Late completion reasoning goes before the open reply, labelled as the latest step

**Evidence.** The change is `fix(session): draw end-of-turn reasoning before the reply it led
to`. The fix is in `complete()` in crates/talaria-core/src/session/reducer.rs and
`SessionState::insert_cell_at` in crates/talaria-core/src/session/state.rs. The recorded goldens
crates/talaria-core/tests/golden/tool-diff.cells.txt and subagent-batch.cells.txt had pinned the
reply-then-reasoning order. The new tests are `completion_reasoning_*` in
crates/talaria-core/tests/integration/session_rules.rs.

**Mechanism.** When the gateway's reasoning display setting is off, Hermes sends no
reasoning.delta. It still attaches the turn's last non-empty step reasoning to message.complete.
The reducer appended that block after the reply that had already streamed, which is still open
at that point, so the thinking was drawn below the answer. A reply that did not stream got the
right order only because complete_text adds it after the push.

Earlier steps of a tool turn are already committed to scrollback, and Hermes does not say which
step the reasoning came from. So the block cannot go back to its true place. It can only go in
front of the uncommitted reply, with a heading ("∴ thinking (latest step)") that says it is a
recap.

**Generalizable rule.** A late-arriving block can only move back as far as the uncommitted
cells. Insert it before the open cell it explains, through one index-shifting helper, and label
it when it cannot reach its true position.

## 2026-11-21 — Wrap user prompts and notices before commit; let the gateway's interrupt line stand alone

**Evidence.** The change is `fix(history): one notice per interruption, word-wrap prompts and
notices`. Files: `crates/talaria-tui/src/history.rs` (`prefixed_wrapped`),
`crates/talaria-tui/src/theme/cells.rs` (the User and Notice arms), and
`crates/talaria-core/src/session/reducer.rs` (the `agent.print` arm, `is_interrupt_line`). The
recorded fixture `fixtures/frames/queue-move-send-now.jsonl` sends `agent.print` "⚡ Interrupted
during API call." and then `message.complete` with status "interrupted". Before the fix it gave
two interrupt notices; now it gives one (`recorded_agent_print_is_visible`). The new test
`wrapped_cell_rows_pass_through_commit_wrap_unchanged` shows that the commit-time `wrap_lines`
no longer adds rows to wrapped prompts.

**Mechanism.** User and notice cells used to give one `Line` per source line. Only the
commit-time `wrap_lines` broke them, and it is a grapheme hard break meant as an overflow guard,
so long prompts were cut mid-word. Assistant text never had this problem because the Markdown
renderer word-wraps it. These cells now use `composer::wrap` at the width minus the 2-column
marker. The Markdown wrapper would not do here: it collapses runs of spaces and would corrupt
pasted code. For interruptions, the per-turn `interrupt_notice` latch only stopped Talaria
repeating its own notice. A Hermes `agent.print` that holds "⚡" and "interrupt" now sets that
latch, so the generic "Interrupted" is skipped. This acts on the revisit trigger in the
2026-11-15 entry "Keep local printed lines alongside existing notices". One caveat:
`composer::wrap` breaks before a word that ends exactly at the edge when a space follows it, so
some rows end one word early.

**Generalizable rule.** Word-wrap every piece of user-facing prose before it reaches the commit
path; keep `wrap_lines` only as the overflow guard.

## 2026-11-21 — The install target comes from the control socket, not a roster request

**Evidence.** In the app, `/ultracode` followed by `y` to the install prompt, and
`talaria workflow skill install --profile default --dry-run`, both ended in the bare notice
`gateway timeout` after five seconds on a gateway whose `profiles.list` reply was not valid
JSON. `resolve_target` in `crates/talaria-workflow/src/skill/report.rs` asked for that
roster on a second connection. The regression tests are `skill_target_wire.rs` in
`crates/talaria-app/tests/integration/` and `workflow_skill_cli.rs` in
`crates/talaria-cli/tests/integration/`.

**Mechanism.** The install target was built from the first row of a `profiles.list` reply
on a second connection. The frame classifier drops a reply that is not valid JSON (the
gateway's encoder had written a bare `Infinity` token into one profile's display
metadata), so the pending call never completes and the caller sees only its own timeout.
The control socket `identify` reply, which discovery had already parsed, carries every
served profile's home folder and answers in milliseconds. `Endpoint::profile_home` now
exposes it, and `target_from_endpoint` accepts it only when it names the same folder the
local rule gives, so `skill install`, `skill status` and `workflow roster` read one folder.

**Generalizable rule.** Take local folder facts from the control socket `identify` reply
(or the local rule), and do not put a roster request in the path of a local file operation.

## 2026-11-21 — Package version checks allow compatibility metadata

**Evidence.** The v0.9.0 release failed `package.py check-binary` after #548 added
a `hermes: ` compatibility line to `talaria --version`. The generated Homebrew
test made the same one-line assumption. Homebrew `brew audit --strict` also
rejects redundant `version` declarations when a final `X.Y.Z` is scanned from the URL.

**Mechanism.** Validate the version on line one and allow only one optional,
non-empty `hermes: ` line, with a final newline required. Return the first line
on success; the Homebrew test compares that line too.

**Generalizable rule.** Check the version line explicitly and validate any allowed
metadata separately instead of comparing the entire output to a version string.

## 2026-11-20 — hc scrollback diagnostics are outside terminal output

**Evidence.** After a TUI scrolled beyond the pane height, live `hc read` appended
`[hc] incomplete: older output may be missing` after the shell prompt. The next
command appeared before that footer, breaking command-output isolation.

**Mechanism.** The footer describes capture completeness rather than PTY output.
Remove only a final line beginning `[hc] incomplete:` in the hc adapter, preserving
all earlier bytes and line endings, including identical lines inside output.

**Generalizable rule.** Separate terminal capture diagnostics from terminal bytes
before comparing successive snapshots.

## 2026-11-20 — Nullable session info must preserve event sequencing

**Evidence.** Live Hermes 0.23.2 sent `session.info` with `"title": null`.
The decoder regression rejected it as a string type error; dropping that event
skipped its sequence and made the following `message.complete` report `SeqJump`.

**Mechanism.** The pinned v0.23.1 `SessionLiveInfo.title` defaults when omitted,
but rejects explicit null. After a failed `session.info` decode, remove only
null entries at the payload object's top level and retry with the same envelope.
A successful retry keeps the sequence stamp; invalid payloads still fail.

**Generalizable rule.** Normalize compatible null defaults before discarding a
stamped event, so decoding drift does not create a false sequence gap.

## 2026-11-20 — Terminal capture newlines can precede prompt input

**Evidence.** Live `hc read` ended a shell prompt with a newline, while the next
capture placed the typed command on that same prompt line. All three command
output readers failed their prefix check; their focused regressions reproduced it.

**Mechanism.** Trim trailing newlines from the earlier capture before comparing
prefixes or whole-line overlaps. The prompt then anchors the appended command
without accepting unrelated history or reusing an earlier completion marker.

**Generalizable rule.** Account for capture-only trailing newlines while retaining
an overlap with the prior terminal output.

## 2026-11-20 — Framed hc input preserves text and pane ownership

**Evidence.** hc 0.1.21 accepts punctuation and UTF-8 through framed
`terminal.attach` when `hc keys` cannot name those characters. The smoke
regressions cover exact bytes without Enter, automatic and legacy input,
and opening a child pane followed by an untagged attach command.

**Mechanism.** After a framed hello, each frame has a nine-byte little-endian
header: channel (`u32`), kind (`u8`), payload length (`u32`). Attaching with
`cols=0` and `rows=0` preserves the terminal size; negotiated `automatic_input`
uses kind 6 (`AUTOMATIC_INPUT`). Flush, close stdin and wait for the connection
process so the input reaches the terminal. Pane creation uses
`hc run --bg --json` with the parent identity intact; `hc send` removes
`HC_TERMINAL_ID` and `HC_SCOPE` so shell commands arrive without sender tags.

**Rule.** Preserve parent identity when creating panes, remove sender identity
when typing shell commands, and finish framed delivery before returning.

## 2026-11-20 — The long help explains `--resume` in two copies

**Evidence.** `flags_help_and_neutralised_errors` locks the sentence "Resume a session by its identifier. `talaria -c` reopens the most recent session for this folder." at the end of the long help, and one collapsed copy beside `--resume`.

**Mechanism.** Clap's derive macro strips the trailing period from a doc-comment short help, so the sentence beside `--resume` lost its final character unless the arg carries `verbatim_doc_comment`. The trailing copy is one line, so the test keeps it whole and collapses whitespace only for the text above it, where the verbatim flag copy appears once.

**Rule.** Do not accept one copy of the sentence, do not drop the backticks, and mark a doc comment `verbatim_doc_comment` when its trailing period must survive rendering.

## 2026-11-20 — Normalize skin colours before every typed runtime description

**Evidence.** The typed `runtime.describe` regression returned `BadResult` for null
entries in `colors`, `light_colors`, and `dark_colors`, while the handshake already
dropped those entries before decoding.

**Mechanism.** `Client::call_with` and the workflow port actor's `HermesPort::wire`
now apply the existing `skin_payload_lenient` override to `runtime.describe`
results before deserialization, retaining valid colour strings and matching the
handshake and application connection paths.

**Generalizable rule.** Apply a wire normalization rule at every decoding path for the same payload.

## 2026-11-19 — `approval.cancelled` ids can be shorter than the count

**Evidence.** The vendored `ApprovalCancelledPayload` description says `cancelled_count` is the number of dropped entries and `request_ids` omits empty or missing ids, so the two can disagree. A live broadcast leaves the envelope `session_id` empty and names the session in the payload. The generated contract rejects an omitted `request_ids` before the reducer. Before this change the reducer ignored the event, and a following answer emitted `RespondApproval`. The queue id is not shown to be the same field as a legacy `prompt_id`.

**Mechanism.** Decode fills an omitted or null `request_ids` with an empty list. The broadcast is routed by `payload.session_id`. Exact `prompt_id` matches are sealed, and a count larger than that number withdraws the rest of that session's open approvals. Another session's cells are not in that state.

**Generalizable rule.** When a withdrawal list can omit ids, seal exact matches and treat the surplus count as the rest of that session's open approvals. Do not treat the match as proof the two id fields are one.

## 2026-11-19 — Prompt limits apply to retained data and rendered rows

**Evidence.** Before the repair, the prompt bounds tests admitted an oversized id, retained a
large edit payload, and produced duplicate cell ids after pruning. An approval description made
of C1 controls drew an 85-row card at width 80 because sanitization expanded each control after
measurement.

**Generalizable rule.** Bound prompt fields at admission, keep cell ids monotonic across pruning,
and measure the sanitized text when enforcing a render limit.

## 2026-11-19 — The attachment denylist is the credential-path property

**Evidence.** `credential_path` named seven env files and nine home directories.
Dropping `Library/Keychains/login.keychain-db` attached it as an ordinary file.
`attachments_service::credential_denylist_matches_stores_keys_and_env_names`
then refused that path, each nested store path, case-insensitive `.pem`, `.key`,
`.p12` and `.pfx` names, the generated `.env.<name>[.local]` matrix, and a
symlink whose canonical target sits in a store. A follow-up review still
attached `.ENV.PROD`, a non-UTF-8 `.env.prod` byte, `library/keychains`, a
UTF-8 symlink onto that byte name, a trailing-space path Hermes would strip,
and an accepted `@file:.env.prod` completion. Those rows now refuse as well.

**Mechanism.** A basename is credential material, in any directory and on the
raw filename bytes, when its ASCII-lowercased bytes are `.env`, `.envrc`, or
start with `.env.`, or when they are `id_rsa`, `id_ed25519`, `id_ecdsa`,
`id_dsa`, or end in `.pem`, `.key`, `.p12`, or `.pfx`. A home path is a store
when a component-wise ASCII-case-insensitive prefix matches `Library/Keychains`,
`.password-store`, `.config/op`, `.config/1password`, `.local/share/keyrings`,
`.config/age`, `.config/sops`, or `.config/git/credentials`, or when the whole
path matches `.git-credentials` the same way. The check also runs on the
canonical path. Before `file.attach`, Talaria checks how local stripping,
quote removal, and common `~` and `$` expansions affect that path. The guard
checks dropped and pasted paths, completion acceptance, and `@file:` references
visible in the submitted draft. It does not check references inside collapsed
pastes, references followed by punctuation or a line range, or gateway-side
path fallbacks. Drafts held before a session opens are checked against the
launch folder without a second check in the opened session's workspace.
`HERMES_HOME` and the inode check stay as they were.

**Generalizable rule.** When a security control is a list, state the
machine-checkable property the list samples and assert the list against that
property.

## 2026-11-19 — A passive channel never answers a server request

**Evidence.** A workflow progress link that matched `Inbound::ServerRequest` with `_ => vec![]`
wrote `{"code":-32603,"message":"request dropped by client"}`. The side and fleet links wrote
`-32601` from `responder.fail`. The channel itself also wrote `-32601` for an unknown method and
for a closed inbound reader, and `-32603` for undecodable request params, before any handler ran.
A same-profile workflow reused the foreground client, and that dispatcher wrote `-32601` for the
workflow session. Hermes treats either error as a skip for every viewer.

**Mechanism.** `ServerRequestPolicy::IgnoreAll` is applied where the frame is decoded. The channel
does not allocate a responder, does not enqueue one, and does not write `-32601` or `-32603`.
Dropping the reader or the queue therefore has nothing left that can answer. App-level `ignore`
stays in place for a request that still reaches a handler. The foreground answers a request only
when its session id is absent or identifies an opened or retained session. A peek that is showing
a masked request, headless print mode, and the configuration session remain owners of their own
sessions.

**Generalizable rule.** A connection that is not the session's prompt owner is opened with
`ServerRequestPolicy::IgnoreAll`. The foreground prompt owner ignores a server request whose
session id is some other session.

## 2026-11-19 — One neutralized-character table for literal text

**Evidence.** Issue #667. An approval card drew `rm` plus U+00A0 plus `-rf` as `rm -rf` on a `TestBackend`, while the gateway still held the original bytes. Five local tables disagreed on U+00AD, U+200B–U+200F and U+2060. `unicode-general-category` 1.1.0 (Unicode 16.0) reports 170 `Cf` characters. The checked-in snapshot is 549 codepoints: those controls and format characters, the tag block, every variation selector except U+FE0E and U+FE0F (including the Mongolian free variation selectors), the default-ignorable marks U+034F and U+17B4..=U+17B5, the Hangul fillers, and the blank-width spaces.

**Mechanism.** `talaria_core::text::is_neutralized` is the shared set. `sanitize` writes a visible stand-in. Alert fields, fleet titles, rewind columns, and the composer consult it. Markdown sanitizes decoded text and link destinations again after the parser expands character references, on both the one-shot and streaming paths. Approval cards draw CR and tab as control pictures so those bytes are not mistaken for a line feed or four spaces. Stored transcript bytes and the submitted command stay as the gateway sent them. U+FE0E and U+FE0F still pass through, because they change the picture.

**Generalizable rule.** A security list is a sample of a property. Pin the property to category data and pin the exact set to a snapshot, so a Unicode release and a quiet deletion both fail the suite. Decode before the last sanitize, or a character reference puts the character back.

## 2026-11-19 — Dependency advisories need a pin or a named waiver

**Evidence.** On the origin/main lock at `85890d4f`, `cargo deny check advisories`
(`cargo-deny` 0.20.2) exited 1 with six findings, and `cargo audit` 0.23.0
exited 1 with `2 vulnerabilities found` plus four warnings. The same advisory
database (1550 advisories) reported no other vulnerability or unsound ID.
crates.io lists `pulldown-cmark` 0.13.6 and `rustix` 1.1.6 as the newest
non-yanked releases in those minor lines (`rustix` 1.1.0 is yanked). After
those two pins, `cargo deny check advisories` exited 0 (`0 errors, 0 warnings,
6 notes`) and `cargo audit` exited 0 with three unmaintained warnings and no
vulnerability or unsound finding.

**Reachability.**

- `RUSTSEC-2026-0414` and `RUSTSEC-2026-0433` (`pulldown-cmark` 0.13.4) both
  require `Options::ENABLE_WIKILINKS`. The advisory text says that option is
  off by default, 0414 is fixed in 0.13.5, and 0433 is fixed in 0.13.6. The
  workspace pin had `default-features = false`. The two parsers set only
  `ENABLE_TABLES | ENABLE_STRIKETHROUGH | ENABLE_TASKLISTS`
  (`crates/talaria-tui/src/markdown/render.rs`, `crates/talaria-tui/src/markdown/blocks.rs`).
  A search of `crates/` found no `ENABLE_WIKILINKS` and no `Options::all()`.
  The pin is now `=0.13.6`.
- `RUSTSEC-2026-0486` (`rustix` 1.1.5) is the unsound zero-length xattr buffer
  path in `getxattr`, `lgetxattr`, `fgetxattr`, `listxattr`, `llistxattr`, and
  `flistxattr`. A search of `crates/` found none of those names. Talaria's own
  `rustix` calls are `fs`, `process`, `termios`, `event`, `io`, and `pipe`.
  The same crate also arrives through `crossterm`, `gethostname`, `tempfile`,
  `alacritty_terminal`, `polling`, and `rustix-openpty`. The advisory's fix is
  `>=1.1.6`, and the pin is now `=1.1.6`.
- `RUSTSEC-2025-0141` (`bincode` 1.3.3, unmaintained) is only a dependency of
  `syntect` 5.3.0, which `talaria-tui` uses for syntax highlighting. `crates/`
  does not name `bincode`. No patched upgrade exists. The waiver stands until
  `syntect` drops `bincode` 1.x.
- `RUSTSEC-2025-0134` (`rustls-pemfile` 2.2.0, unmaintained) is a
  dev-dependency of `hermes-client` and is used by the TLS mock fixture
  (`crates/hermes-client/tests/support/mock_gated.rs`). The waiver stands until
  those tests move to `rustls_pki_types::pem::PemObject`.
- `RUSTSEC-2026-0543` (`chrono` 0.4.45, unmaintained, all versions) is a normal
  dependency of `talaria-app`, `talaria-cli`, and `talaria-workflow`. Replacing
  it with `jiff` or `time` is outside this gate. The waiver stands until a
  dedicated migration.

**Gate.** `deny.toml` uses cargo-deny schema version 2, denies yanked crates,
sets `unsound = "all"` so an unsound advisory fails for every crate in the
graph, denies every unmaintained advisory, and ignores only the three IDs
above. cargo-deny 0.20.2's default `unsound = "workspace"` reports an unsound
advisory only when a workspace member depends on that crate directly.
`vulnerability` stays unset, and every vulnerability remains an error. Ubuntu
CI runs `cargo deny check advisories` with `cargo-deny` 0.20.2 unless the
change is docs-only. Dependabot watches the `cargo` ecosystem on the same
monthly schedule as GitHub Actions.

**Generalizable rule.** Ship a patched release for a vulnerability or unsound
advisory, and keep an unmaintained advisory only with an explicit revisit.

## 2026-11-19 — Talaria-owned files are owner-only

**Evidence.** The background client log created `~/.talaria`, `~/.talaria/logs`, and
`client.log` with the process umask, and the kanban live-compile input
`talaria-live-compile-<pid>.js` was created the same way. Prompt history, the
recorder, the remote token store, and workflow run directories already use
`0700` directories and `0600` files.

**Mechanism.** Log directories are created and opened from the home directory
with `NOFOLLOW`, and a handle is chmodded only after `fstat` shows an owned
directory. A log other users can read is copied to a new `0600` file and
renamed into place under an exclusive lock, so an existing reader keeps the old
inode. The live-compile input is created inside an owner-only temporary
directory that stays alive until the compiler exits, and `create_new` still
refuses a pre-existing path or symlink.

**Generalizable rule.** Every Talaria-owned state or temp file is owner-only
unless a recorded decision says otherwise.

## 2026-11-15 — Keep compatibility and exact-pin release evidence separate

**Evidence.** The release catalogue's existing live command uses the supported
gateway floor, while an exact-pin pass needs an additional selector.

**Mechanism.** An operator gate copies the live command with exact-pin selection;
fixture replay gates are independent, and blank records contain no outcomes.

**Generalizable rule.** Give distinct release claims separate gates and leave
acceptance records empty until an operator supplies evidence.

## 2026-11-15 — Isolate the release comparison step

**Evidence.** Watcher checks identify a step from its id to the next named step,
and an issue search can return titles that only contain the query.

**Mechanism.** Named boundaries keep installation outside comparison; exact
title matching prevents unrelated search results from suppressing a release.

**Generalizable rule.** Keep discovery separate from costly work and verify
search results against the exact identifier before using them as a guard.

## 2026-11-15 — Restore path kinds across failed generated updates

**Evidence.** The compatibility-write failure test starts with a directory at
`docs/compatibility.md`; restoring it as file bytes would destroy its original
kind. A pin update also generates files that may not have existed before the run.
Compiler paths that select a runbook case can precede the final diagnostic lines.

**Mechanism.** The update snapshots file bytes, directories, and absent outputs
before writing, including the complete generated tree. Failure removes additions
and restores original paths. Full stderr remains available for classification
while the displayed error stays on one line with its last three stderr lines.

**Generalizable rule.** Snapshot every derived output and its original path kind,
and preserve diagnostic evidence separately from its compact presentation.

## 2026-11-15 — Restore waiting requests from the canonical resume snapshot

**Evidence.** At Hermes v0.23.1, `gateway/session_server_requests.py` returns
waiting replayable requests as `{id, method, params}`. The vendored canonical
snapshot exposes that list as optional `open_requests`, separate from `prompts`.
An unanswered client responder sends an error when dropped unless ignored.

**Mechanism.** Snapshot reduction restores one open request cell per id, skips
clarify entries already represented by prompts, and preserves the snapshot's
execution generation. Recovery removes matching masked responders with
`ignore()`, leaving the existing connection-replacement drain in place and
sending no answer. Recovered requests contribute to attention while awaiting
their own presentation and answer path.

**Generalizable rule.** after a reconnect, the sudo, secret and clarify requests that are still waiting come from the resume result's open-requests list, not from replayed events

## 2026-11-15 — Deduplicate sign-in notices before changing their order

**Evidence.** `NoticeStore::apply_show` moves a replaced key to the newest slot.
Replaying an unchanged sign-in link after its code would therefore move the
link past that code, making a walk in show order treat it as a new pair.

**Mechanism.** The reducer leaves unchanged `login:` text in its existing slot.
Changed sign-in text remains a new show. The store keeps raw text for pairing
and status display; only transcript cells receive the copy instruction.

**Generalizable rule.** When order encodes an interaction, suppress duplicate
updates before changing that order, and keep display instructions out of the
stored values used to reconstruct it.

## 2026-11-15 — Allow unused helpers in generated schema modules

**Evidence.** Hermes v0.23.1 defines `SubagentRosterEntry.background` and
`SubagentRosterEntry.subagents` as integers with default `0`. With cargo-typify
0.8.0, `generated/schemas.rs` uses `#[serde(default)]` on both fields but still
emits `default_i64` in `pub mod defaults`. The unused helper fails clippy with
`-D warnings`.

**Mechanism.** cargo-typify 0.8.0 optimizes an integer default of `0` to serde's
intrinsic default while still emitting `default_i64`. The published schema and
the generated field behavior agree; the helper has no remaining caller.

**Generalizable rule.** Put justified lint allowances in the generator's schema
module header and regenerate. Keep generated helper bodies untouched and keep
consumer code subject to the workspace's warning checks.

`0.22.10` changes from `NewerThanPin` to `OlderThanPin` when the pin moves from
v0.22.4 to v0.23.1; it remains above the current minimum until #549 raises
`MIN_COMPATIBLE_VERSION`.

## 2026-11-15 — Keep local printed lines alongside existing notices

**Evidence.** At pinned Hermes v0.22.4, `gateway/local_viewer_events.py` joins
printed arguments into `agent.print` text. `gateway/run_turn_runner.py` installs
that callback only for an unmuted local-viewer turn and restores it afterward.
The recorded delegation and interruption both contain printed lines.

**Mechanism.** An explicit reducer arm trims Unicode whitespace at the ends and
appends one final system notice for each nonempty line. Interior spaces and
repetitions remain. Missing or invalid text is consumed without a diagnostic
for an unknown event, and status and attention are unchanged.

**Generalizable rule.** Keep printed local-turn text in sequence without turning
it into status or a request for attention.

**Revisit.** the lines may repeat what Talaria already shows for a delegation or an interruption, and that this is revisited if operators find it noisy.

## 2026-11-15 — A dropped alert must not move the tracker window

**Evidence.** The foreground and fleet alert regression exercises a shared gate
that drops an alert before another alert of the same urgency arrives.

**Mechanism.** `observe` recorded `last_alert` before `on_foreground_alert`
could drop the alert, moving the tracker window while the gate window stayed put.

**Rule.** Record the tracker time only after the shared gate admits the alert.

## 2026-11-15 — Remember approval notes across submission outcomes

**Evidence.** The approval-note regression checks that a refused follow-up is
offered as a draft and retained in a notice, while other submissions keep their
existing behavior.

**Mechanism.** `submit_outcome` offers ledger text only for a retry and reads the
ledger only on the open session. `PromptDone` now remembers note text by submission
id before applying the submit event.

**Rule.** Keep the follow-up text with its submission id until a definitive outcome
so a refusal can return it even after a session switch.

## 2026-11-14 — Clipboard requests need a finished reply and honest feedback

**Evidence.** The copy command regression checks finished and interim replies,
oversized text, missing sessions and terminal escape removal before copying.

**Mechanism.** A terminal clipboard request has no confirmation, and an assistant
may emit interim text before its final transformed reply.

**Generalizable rule.** Select sealed non-interim text and report a clipboard
request without claiming that the terminal completed it.

### 2026-11-14 — Rewrite fleet approval hints after painting

**Evidence.** Fleet peek screen checks distinguish the card row from the answer
footer, which reads `card_hint` from the shared prompt stack.

**Mechanism.** The peek rewrites only the card rectangle after `session_body`.
`card_hint` must still see `Ctrl+C deny and stop`; otherwise the answer-focus
overlay footer repeats its replacement clause.

**Rule.** Rewrite the painted card, leaving the shared stack hint intact.

## 2026-11-14 — Inline theme colours need their own drawing path

**Evidence.** `inline_user_and_notice_use_theme_colours` checks the four inline
colours and cleared backgrounds; the catalogue now marks 33 names reserved.

**Mechanism.** User and notice cells fell through to `PlainCellLines`, while
`ViewStyles::inline` already resolves a token with its background cleared.

**Generalizable rule.** Paint inline tokens through `ViewStyles::inline` without
adding a theme field or a surface binding.

## 2026-11-14 — Skin tolerance must precede contract decoding

**Evidence.** The connection regressions exercise null colours in the ready payload,
the handshake describe result, and a supplied dial's describe result, retaining a
quoted colour in each path.

**Mechanism.** YAML reads an unquoted `#` as a comment, producing a null colour.
Generated string maps reject it before Talaria's lenient skin reader can run.

**Generalizable rule.** Apply narrowly scoped wire compatibility before typed
decoding, and preserve unrelated invalid values for normal validation.

## 2026-11-14 — Debug output needs the recorder's redaction boundary

**Evidence.** The recorder debug regressions exercise ticket credentials, host
substitutions and short needles alongside existing header redaction tests.

**Mechanism.** Derived `Debug` exposes the endpoint, ticket subprotocol and
substitution needles even though the recording header withholds or replaces them.

**Generalizable rule.** Apply the same disclosure boundary to diagnostic output
as to the persisted representation, including values rejected during validation.

### 2026-11-14 — Workspace hints need their own layout budget

**Evidence.** The workspace draw takes one hint, the checklist chord.

**Mechanism.** A footer that prints only that hint can name the checklist while
hiding the transcript key.

**Generalizable rule.** Draw a second hint from the hint strings and available
width in `ChecklistStyle.hint`; omit it before layout if the sections and the
new row exceed `max_live_height`.

### 2026-11-14 — A withdrawn approval settles without a cancellation handler

**Evidence.** `withdrawn_approval_leaves_on_settled_and_cancelled_leaves_it`
checks settlement with only `prompt_id` and `execution_generation`. At Hermes
v0.23.0 the older server announces cancellations from `_teardown_session`,
`_interrupt_session_turn`, and `_recover_unreachable_compute_host_turn`.

**Mechanism.** `approval.settled` matches the prompt id and settles the cell.
The `approval.cancelled` arm does not read `request_ids`, so even a payload
naming `p1` leaves that cell open. `open_prompts` excludes the settled cell.

**Rule.** Do not take `approval.cancelled` off the silent list.

### 2026-11-14 — Prompt recordings depend on the gateway asking

**Evidence.** At Hermes v0.23.0, `gateway/session_sudo_prompt.py` and
`gateway/session_secret_prompt.py` send viewer requests with methods `sudo`
and `secret`. Both accept an empty `value` as a skip. The terminal tool can
bypass a sudo request when a password is already available or unnecessary;
the skill viewer requests only missing required environment variables.

**Mechanism.** The recorder answers these requests with an empty value and
requires a later completion for the same session before accepting a recording.
The completion status is not evidence of a prompt. An absent request produces
an environment precondition diagnostic and discards the temporary recording.

**Generalizable rule.** Prove an interactive prompt with its recorded request
and subsequent completion; do not manufacture a fixture when the environment
does not exercise that interaction.

### 2026-11-14 — A generated-contract pin and a live gateway floor answer different questions

**Evidence.** At Hermes v0.23.0, `gateway/control_socket.py` includes the identity
fields from `gateway/status.py`, which reads `get_code_identity()["version"]`.
`hermes_cli/version_info.py` sets that value to `base_version`; the separate
display version can contain a `+` suffix. The fail-first tests for issue #554
distinguish a supported version with a different commit from an exact-pin run.

**Mechanism.** `hermes_contract::pinned` keeps the generated-contract revision
check unchanged and gives live callers a separate version floor. Callers print
both identity fields before admission, check an optional feature floor before
profile lookup, and resolve request profiles from `TALARIA_LIVE_PROFILE`.
Pure parsing helpers let tests cover these choices without changing process
environment variables.

**Generalizable rule.** Keep schema provenance separate from runtime support,
report the runtime identity even when admission skips, and make exact-revision
verification an explicit mode.

## 2026-11-14 — Fixture faults must follow the pin

**Evidence.** `tools/smoke/tests/integration/steps4a.rs` planted the missing
`running:` detail by matching a literal release and commit prefix.

**Mechanism.** The doctor screen loaders expand their tokens from `PINNED`
before applying faults, so a literal fault target disappears on the next pin
change. Matching the checker's stable `running: ` prefix preserves the exact
failure reason; the built-for fault derives its text from the pin.

**Generalizable rule.** Derive versioned fault targets from the same pin as
their fixtures, or match the stable text the checker requires.

## 2026-11-14 — Close the transcript overlay before painting its replacement

**Evidence.** The CLI process regression exercises the transcript pager's closing
frame in both inline and workspace layouts. Previously, the composer remained blank
until another event.

**Mechanism.** The close action cleared pager state, but the terminal overlay remained
open until after the live or workspace draw. Both draws skip painting while an overlay
is open.

**Generalizable rule.** Track which view owns the terminal overlay and release a closing
transcript's overlay before drawing the view beneath it.

### 2026-11-14 — Release checks must follow rendered state and isolate run history

**Evidence.** Issue #651 records MiniMax wrapping deferred `tool_call` list
arguments in XML `<item>` elements, timed-out checklist turns remaining active,
and counting checks reading numbers from rendered `⎿` tool-output blocks.
The v0.8.0 theme syntax, selected model rows, four-tab providers dialog and
active-work indicators also differed from older smoke and live-test expectations.

**Mechanism.** `tools/smoke/src/steps2a.rs` requests `todos` as a JSON-encoded
string when using deferred `tool_call`, avoiding the XML list wrapper, and sends
Esc to interrupt timed-out checklist turns before waiting for quiet. In
`tools/smoke/src/steps.rs`, `COUNT_PROMPT` requests plain text without tools;
`tools/smoke/src/screen.rs` excludes `⎿` blocks and their indented continuations
from counting. Updated checks recognize current picker, theme and providers
rendering and wait for overlay closes and asynchronous refreshes. Live tests
read active work from the status bar, use unambiguous text-only prompts, wait for
the pause acknowledgement and interrupt stalled turns before detaching.
`TALARIA_RUNS_DIR` under each smoke run's scratch directory keeps startup and
resume from inheriting unrelated workflow history.

**Generalizable rule.** Match release checks to current rendered state, quote
structured arguments when provider wrappers alter lists, cleanly interrupt
timed-out turns, and isolate persistent artifacts for each run.

## 2026-11-14 — Repeated wrapping and serialization consume streaming CPU headroom

**Evidence.** A `/usr/bin/sample` profile of `talaria --bench-replay queue.jsonl`
attributed 117 of 403 active CPU samples to `PlainTextSection` double-wrapping
in `crates/talaria-tui/src/live.rs`, 95 of 403 to grapheme iteration and string
allocation in `wrap_lines` in `crates/talaria-tui/src/history.rs`, and 114 of 403
to `ReplaySource` calling `frame.to_string()` in
`crates/hermes-client/src/replay_source.rs`.

**Mechanism.** Layout measures a section and then renders it at the same width,
so wrapping independently in both calls repeats cloning and allocation. Printable
ASCII spans have one column per byte and need neither grapheme iteration nor a
new string when they fit intact. Parsed replay frames are immutable, so serializing
them on every timed delivery repeats work that can be done once during loading.
Caching rows per section width and inbound JSON text trades retained memory for
less repeated work while preserving Unicode wrapping and replay timing.

**Generalizable rule.** Profile the full streaming path, reuse immutable work
between measurement and rendering, and move invariant preparation out of timed
delivery loops before changing performance budgets.

## 2026-11-12 — Status capability replies use compact wire delimiters

**Evidence.** Live terminal acceptance received an Operating System Command 7501
capability reply from `hc` with payload
`?:states=idle,working,done,blocked,error:kinds=permission,question,auth`.
The parser accepted only the spaced prose form and reported no support.

**Mechanism.** Colons separate capability fields on the wire without spaces.
Spaces around the colons in the prose description were interpreted as required
bytes. The amended probe tests exercise both forms with both reply terminators.

**Rule.** Accept compact and spaced field delimiters in status capability replies,
while matching comma-separated capability names without trimming spaces.

## 2026-11-04 — Persistent workspace ownership must outlive temporary overlays

**Evidence.** The new workspace terminal tests initially failed on inert entry,
draw and leave stubs. With workspace ownership separated from the temporary
overlay, all nine tests pass, including a nested picker, resizing both ways,
zero-byte idle frames, and equal streaming-frame byte counts after 3 and 5,000
queued lines. The orderly-quit test retains 2,000 completed lines exactly once
and in order. The existing inline overlay and scrollback tests remain unchanged.

**Mechanism.** Closing a temporary overlay must invalidate the workspace frame
without leaving the alternate screen or draining its queue. Only returning inline
or orderly restoration drains finished output. The queue keeps logical lines in
memory; it grows with completed output and is not durable across a process crash.
Local output has no transcript cell, so its on-screen order comes from sequential
commit callbacks, not the reducer's already-advanced committed-cell count.

**Rule.** Keep persistent terminal ownership separate from temporary overlays,
and preserve non-cell output in the same ordered presentation stream as cells.

## 2026-11-02 — Restoring `target/llvm-cov-target/debug` without `CACHEDIR.TAG` breaks Cargo 1.98 package cleaning

**Evidence.** During v0.7.1 pull-request verification (`PR #493` run `41550281644` and `PR #498` run `41550273895`), `cargo llvm-cov --workspace --ignore-filename-regex /generated/ --fail-under-lines 80` logged `error: cannot clean .../target/llvm-cov-target: missing or invalid CACHEDIR.TAG file` (`exit status: 101`) and then failed report generation with `warning: 128 functions have mismatched data`.

**Mechanism.** When `actions/cache/restore` restores only `target/llvm-cov-target/debug`, it creates the parent directory `target/llvm-cov-target` without the root `CACHEDIR.TAG` file that Cargo writes when initializing a target directory. Cargo 1.98 refuses `cargo clean --package ... --target-dir target/llvm-cov-target` when `target/llvm-cov-target` is non-empty and lacks `CACHEDIR.TAG`, leaving stale workspace test binaries from an earlier commit alongside newly compiled binaries.

**Generalizable rule.** Whenever caching a subdirectory under a Cargo target directory (such as `target/llvm-cov-target/debug`), ensure the parent target directory's `CACHEDIR.TAG` is preserved or recreated before `cargo-llvm-cov` runs `cargo clean`.

## 2026-11-02 — Hermes skin completion omits the exact argument

**Evidence.** A live `complete.slash` call against Hermes v0.22.4 at `4d04303818b61bf3aa09278af48356315515965b` listed `ares` for `/skin `, but returned no items for `/skin ares`. The pinned `hermes_cli/commands_completion.py::_prefix_completions` skips exact matches by default; the gateway caps argument completions at 30. See [issue #466](https://github.com/infiquetra/talaria/issues/466#issuecomment-6590208368).

**Rule.** To validate a skin, check a shorter prefix for the exact name and treat an exhausted 30-item result as inconclusive.

## 2026-11-02 — A goal's final snapshot can arrive without a verdict note

**Evidence.** At pinned Hermes commit `4d04303818b61bf3aa09278af48356315515965b`,
`gateway/session_viewer_automation.py:140-170` publishes the evaluated control snapshot without
a status note. `gateway/run_goals.py:227-279` can defer a note until response delivery, whereas
`tui_gateway/prompt_turn.py:375` emits it immediately. The completion tests in
`crates/talaria-core/tests/automation_reduce.rs` failed for missing snapshot notices before
the reducer retained `last_verdict` and `last_reason`.

**Rule.** Use the observed goal lifecycle to report completion from its snapshot, deduplicate
only Hermes's completion note, and reset the marker when a goal is cleared, replaced or resumed.

## 2026-11-02 — Queue observation time must survive snapshot replacement

**Evidence.** The application regression tests in `crates/talaria-app/tests/queue_waiting_age.rs`
rebuild a session after twenty minutes with an unchanged admission id and a newly discovered row.
The original row must retain its measured age; only the new row has a minimum age.

**Mechanism.** Reconnect, session reopening, rewind and retained-session recovery construct fresh
queue state from snapshots. Carry first-seen observations by admission id into those snapshots,
and start newly discovered rows when the application supplies its monotonic time, rather than
when the snapshot is decoded. Schedule the next observed minute boundary even without network input.

**Rule.** Preserve client observation times across snapshot rebuilds, and mark snapshot discoveries
as minimum ages rather than claiming a server admission time.

## 2026-11-01 — Hermes evolved profile symlinks canonicalize into `profiles/.gen/<name>/<generation>`

**Evidence.** Running `talaria` against a live Hermes gateway whose `profiles/` directory contains evolved profile symlinks (`profiles/<name> -> .gen/<name>/<generation>`) failed during discovery (`crates/hermes-client/src/discovery.rs`) with `DiscoveryError::InvalidIdentity` (`"the gateway reported an identity Talaria cannot use."`).

**Mechanism.** Hermes `SessionAuthorities.served_profiles()` resolves each served profile home with `os.path.realpath(home)`, reporting `"home": "<root>/profiles/.gen/<name>/<generation>"` in the `identify` reply. Because `named_home(path)` in `crates/hermes-client/src/discovery.rs` checked only whether `path.parent()` was named `"profiles"`, it classified evolved profile generation paths as `"default"`, colliding with the root `"default"` entry and failing duplicate-name validation. Extracting the profile name from either `<root>/profiles/<name>` or `<root>/profiles/.gen/<name>/<generation>` (via `named_profile_name`) resolves evolved profiles under their public profile name while preserving duplicate detection and named-home `ensure` guards.

**Generalizable rule.** When classifying or extracting profile names from canonicalized Hermes profile home paths, recognize both direct `<root>/profiles/<name>` directories and evolved `<root>/profiles/.gen/<name>/<generation>` targets.

## 2026-11-02 — Cache fixtures need canonical temporary paths

Python's temporary-directory helper preserves a symlinked temporary-directory prefix. The tool
cache deliberately rejects noncanonical workspace paths, so four policy tests failed with the
default macOS temporary-directory alias. A regression using an explicit directory symlink failed
at that same admission check. Resolving the fixture root makes all 22 checks pass without changing
the production path guard or requiring an environment override.

Rule: canonicalize temporary fixture roots before exercising policies that require physical paths.

## 2026-10-31 — ACP completion needs observation at receipt and publication

The current macOS ACP failure observed Working at the test's 300 ms checkpoint.
Prompt acknowledgement only confirms sending; a mock sent record precedes flush
and does not prove application receipt. Temporary fixture-only bounded traces
now distinguish write/flush, receipt, finish, publication and checkpoint events.
Per-process monotonic clocks are incomparable; incomplete traces prove no cause.
No native execution or historical-cause qualification is claimed by this change.

Rule: retain bounded boundary observations before fixture destruction, preserve
the original assertions and deadlines, and distinguish observation from cause.

## 2026-10-30 — Cargo 1.98 release-profile debuginfo stripping corrupts `rquickjs-macro` on macOS

**Evidence.** Running `cargo build --release --workspace` (`release-build` gate) and `cargo test --workspace --release` (`live-tests` gate) in `tools/release/gates.tsv` on macOS (`aarch64-apple-darwin`) failed in `rquickjs v0.14.0` with `E0463: can't find crate for rquickjs_macro`, and `dlopen` on `target/release/deps/librquickjs_macro-*.dylib` reported `mis-aligned LINKEDIT string pool`.

**Mechanism.** When `debug = 0` (the default for `release` and `bench`), Cargo 1.98 defaults `strip = "debuginfo"` and passes `-C strip=debuginfo` to `rustc`. On macOS, stripping debug symbols from `librquickjs_macro-*.dylib` after linking `rquickjs-core` and its C archive (`rquickjs-sys`) leaves a misaligned Mach-O `__LINKEDIT` string pool that `dyld` refuses to load. Commit `da6907cd` set `strip = "none"` on `[profile.dev]` and `[profile.test]`; setting `strip = "none"` on `[profile.release]` and `[profile.bench]` in `Cargo.toml` prevents `-C strip=debuginfo` on release and benchmark builds as well.

**Generalizable rule.** When a workspace disables `strip = "debuginfo"` on `dev` and `test` profiles to avoid macOS Mach-O `__LINKEDIT` corruption in proc-macro dylibs that link native archives, apply `strip = "none"` to `release` and `bench` profiles as well.

## 2026-10-30 — Drift workspaces need recorded frames outside the crate

**Evidence.** Diagnostic run 41137840436 on the logging repair built the contract,
but binding tests failed to compile because `overrides.rs` includes the root
`fixtures/frames/model-switch.jsonl`. The contract's session-info tests also read
`queue-edit-remove.jsonl` from that root tree. The earlier run's cause remains unknown.

**Mechanism.** The isolated drift workspace copied the crate but omitted its root
recordings. Copying the frames tree preserves those relative paths; a focused
synthetic regression checks nested, byte-preserved copies. The prior logging suite
passed 41 tests; native verification of this fixture-copy change and a new-head drift
run remain pending.

**Rule.** Include external test inputs when constructing isolated workspaces, and
preserve the original test paths and contents.

## 2026-10-30 — Drift failures need diagnostics in the job log

**Evidence.** Inspection of `tools/contract-gen/contract_gen.py` found that drift
captured combined Cargo output but retained only lines containing `FAILED` or
`test result:`. Compiler source context and assertion details can contain neither.
The assembled release, catalogue and phase report went only to the summary file,
so an exit code alone could survive in the job log. This explains diagnostic loss;
it does not establish the cause of an earlier failed run.

**Mechanism.** Each phase now prints its label, exact argument vector and numeric
return code, with the complete captured output on failure. The concise report is
printed before its identical summary-file write, so a summary-write error leaves
the report visible and still fails. Build, binding and documentation results keep
their existing gate; recording failures remain informational. New behavioral tests
cover these paths with temporary fixtures and mocked external boundaries. Runtime
negative and positive verification of that logging repair passed 41 tests; the
subsequent fixture-copy repair has its own verification pending.

**Rule.** Emit actionable failure evidence through the job log before writing an
optional presentation surface, and preserve the original failure semantics.

## 2026-10-30 — Release packages need runner and artifact checks

**Evidence.** The packaging tests construct Mach-O and ELF headers, exercise the
static-link check and compare reproducible archive bytes. The release workflow
waits for all target artifacts, verifies their checksums and only then creates a
release; a rerun hashes existing assets before uploading missing files. GitHub's
[runner retirement announcement](https://github.com/actions/runner-images/issues/13518)
states that `macos-14` has scheduled brownouts and retires on 2026-11-02.

**Generalizable rule.** Validate platform and linkage from the artifact, guard
published bytes on retries, and recheck runner availability before the dry run.

## 2026-10-30 — A formula test needs a real Homebrew installation

**Evidence.** The offline suite compares the formula against its independently
written golden file and checks Ruby syntax. The package-check workflow also
installs and tests a generated formula through a temporary local tap; that live
runner check remains to be observed on the pull request.

**Generalizable rule.** Treat a golden template as an offline guard, and use a
real package-manager installation to establish runtime compatibility.

## 2026-10-29 — Voice mode and capture have different gateway owners

**Evidence.** Hermes v0.22.4 `gateway/session_config.py:123-151`,
`tui_gateway/methods_voice.py:59-67,798-871`, and
`tui_gateway/ws_legacy_fallback.py:31-62`.

**Mechanism.** Session voice mode belongs to the shared session authority, while
microphone capture and speech run in the gateway's legacy sidecar. The WebSocket
allows the voice fallback for an interactive grant, and disconnecting a client does
not itself stop an active push-to-talk capture.

**Generalizable rule.** Change mode through the session command, never a global voice
toggle; stop an open capture before detaching and report an unconfirmed stop.

## 2026-10-30 — Key slots and retained sessions carry hidden identity

**Evidence.** During the voice merge, an action list ordered differently from its enum
assigned the voice chord to the Vim toggle. The retained-session map also changed from
session IDs to profile-and-session keys. The key-map invariant and retained voice-notice
tests now cover these cases, including duplicate session IDs across profiles.

**Rule.** Keep action list order aligned with enum indices, and use the existing
profile-aware resolver for retained sessions.

## 2026-10-29 — Inline code can contain a raw URL

**Evidence.** The speech filter regression covers URLs inside inline code and inside
parenthesized prose, as well as a non-closing fence-like line inside a code block.

**Mechanism.** Markdown delimiters can surround a URL without making its destination
safe to speak; a code-block marker with a non-whitespace suffix is not a closing fence.

**Generalizable rule.** Remove URL tokens even inside inline code, and require a real
matching fence before resuming spoken prose.

## 2026-10-30 — Consolidated coverage still needs native timing and documentation checks

**Current input.** The layout is refreshed onto merged `5e6b6da`, preserving the
current reconnect/UI regressions, ACP and Herdr inputs, release checks, CLI
documentation tests, guides, migration fixtures, Cargo declarations and pins.
That merge's native Linux/macOS and coverage runs passed. Those results qualify
the old layout, not this consolidation or repeated stability of earlier failures.

**Mechanism.** The existing required Linux `rust-check` context now owns one full
instrumented workspace execution with the unchanged 80% floor and `/generated/`
exclusion. Native macOS still runs the complete workspace. Linux first lists and
executes the exact native keystroke case with its original 16 ms p95 / 33 ms worst
budgets, then lists and executes native workspace doctests with default features
and ignore policy. The focused `--include-ignored` never extends to the workspace
or operator-configured live ACP cases. Native and coverage cache roles stay separate;
cache outcomes never replace execution.

**Documentation scope.** The retained native baseline records nine passing examples
across eleven doctest scopes, including the original compile-fail example and
patterns guide. `crates/talaria-cli/tests/docs.rs` is an ordinary integration target
covering the user guide and migration pages; it remains in the full workspace run.
Displayed test-summary occurrences are not globally unique case counts. Collection
alone does not prove doctest execution, and `cargo llvm-cov --no-run` is report-only.

**Failure handling and limits.** LCOV writing and upload are attempted after Linux
failure; report or upload failure remains fatal. The retained `rust-coverage`
context accepts only exact matrix success without another workspace run. Source
and inert-command shell controls do not establish compiled case parity, measured
coverage, artifact transport or hosted cancellation. Both final source reviews,
current native/doc/instrumented inventory reconciliation and full hosted checks
remain required; no new warm run or savings claim follows from this layout change.

**Rule.** Consolidate duplicate execution only after preserving each native-only
obligation and keeping its failure inside the existing required context.

## 2026-10-30 — Preserve an unknown admission through worker completion

**Mechanism.** Backend retention alone is insufficient when a worker reports a refused resend: the fleet reducer clears its unconfirmed marker and a later Enter can allocate a new submission ID. The resend worker now reports the existing unknown outcome only when a refused attempt still has an authoritative pending service entry. A genuine remote refusal has already removed that entry, even when its reason is literally `not connected`. Fresh sends and direct service outcomes are unchanged; no reason-string classification or automatic resend is added.

**Evidence.** Two new round trips drive the real reducer, effects, worker, service and wire with a counting, distinct-ID factory. Before the worker correction, the UI pending-state assertion fails while the genuine remote-refusal control passes. After the correction, the complete peek target passes all 19 cases; formatting and whitespace checks pass. The original 17 case bodies and assertions remain intact. Explicit resumed sends retain the original text and ID; a real refusal permits a different ID for a later fresh send.

**Fixture limits.** The resumed snapshot must retain the initial gateway-ready replay epoch: changing it simulates a backend restart and suppresses replay. That fixture mismatch was corrected. An intermediate setup run also observed an unexplained extra initial connection and failed the unchanged barrier before either oracle; its failure is retained, with failure-only wire diagnostics added. The final before/control and 19-case after runs pass, without asserting repeated stability. The earlier hosted ensure I/O cause remains unresolved; full hosted OS and workspace coverage qualification is still required.

**Rule.** Preserve uncertainty across every consumer of a completion, and distinguish it with typed state rather than presentation text.

## 2026-10-30 — A known-unsent resend must preserve an earlier unknown reply

**Mechanism.** A peek reply whose connection drops has an unknown result, so its text and submission ID remain available for explicit resend. During reconnect, the channel can return typed `CallError::NotConnected` before writing a request. Mapping that error to a public refusal previously cleared the earlier unconfirmed reply. The service now retains the entry for this typed transport error while preserving the public refusal and the existing treatment of genuine RPC refusals, including a remote reason literally saying `not connected`.

**Regression.** The existing `reply_failures_and_resend` case now holds the mock's second connection before its handshake, checks that an explicit disconnected resend sends nothing, releases the barrier, and waits for the client's new `Connected` generation before one explicit resend. Its original refusal, unknown-result, success and identical-payload assertions remain. Controls cover another unknown resend, a different open row, and the same-text remote refusal. The barrier is disabled by default. No automatic resend is added.

**Diagnostics and limits.** The ensure test's failure arm now records only its I/O error kind and bounded lifecycle counters. The original I/O cause remains unresolved. Initial native and instrumented attempts stopped at locked dependency resolution. After the cache was restored, the original-runtime peek binary compiled all 17 cases, but the focused regression stopped at the mock's port bind; a separate loopback probe returned `EPERM`. The repaired source was restored without changing the tests. Subsequent permission-capable execution at the same unprivileged UID reproduced the original `nothing to resend` failure, passed the same forced case with the repair, and passed all 17 native peek cases and all 26 instrumented connect cases. The tests, locked dependencies and test budgets were unchanged. Full workspace, native macOS, coverage-floor, benchmark and contract qualification remains required. Formatting and source/assertion inventory checks passed; no workspace coverage percentage is claimed.

**Rule.** Preserve typed transport disposition through presentation mapping, and synchronize reconnect tests on client readiness rather than a server's accepted-socket count.

## 2026-10-30 — Historical recordings and active version values have different roles

**Evidence.** The release metadata check found development-version literals in workflow test manifests and in three recorded doctor screens. The manifest values follow the workspace version, while the recordings retain the exact bytes captured at the time.

**Mechanism.** A hard-coded active version becomes stale at the release bump; rewriting a recording would change the historical evidence.

**Rule.** Derive active test versions from package metadata and keep historical recordings intact in the documented archive.

**Verification.** The metadata suite initially passed eight cases and failed on the stale development-version literal. It passed all nine after the version-source and recording-location corrections. The relocated screen readers also passed their smoke regression tests.

## 2026-10-30 ACP adapter: one fleet for non-Hermes agents

The Hermes v0.22.4 ACP server projects the gateway rather than owning an independent execution
engine (`acp_adapter/entry.py`, `server.py`, `gateway_server.py`). Non-Hermes agents therefore use
ACP directly as subprocesses while Hermes sessions remain on the native Hermes gateway. The
external fleet seam (`S1..S6` in `feat(fleet-seam)` commit `be8c770cd505ea6e0a15c7a7c67fd334927531ce`,
reviewed before the adapter commit) adds backend-tagged rows, responder-keyed permission items,
external transcript peek cells, backend-routed answer/stop commands, external launch targets, and
the single shared `talaria_core::text::sanitize_terminal_text` replacement table. ACP schema
v1.27.0 (`2026-10-27`) pins wire `protocolVersion = 1` over subprocess stdio.

2026-10-30 evidence: `live_acp_session_reaches_the_fleet` (`LIVE_ACP_RESULT: PASSED agent=opencode`)
and the recorded real-agent fixture (`fixtures/acp/mock-agent-session.jsonl`, captured from
`opencode acp` / OpenCode 2.1.2) verified end-to-end fleet row creation, streaming updates, and
usage reporting with file and terminal powers refused by default.

Rule: keep protocol ownership and permission responders explicit when different backends share a
fleet view, and refuse client filesystem and terminal powers unless explicitly enabled per agent.

## 2026-10-29 — Release checks need an external test fixture and a stable tree

**Evidence.** The release runner's temporary repositories contain gate definitions supplied by the test harness, while a separate case introduces a real untracked file and expects the runner to refuse it. A quiet grep also produced no output for the next process in a pipeline.

**Mechanism.** Fixture configuration must be ignored explicitly in the temporary repository, and `grep -q` consumes its input without forwarding matching lines.

**Rule.** Keep test-supplied gate files outside the dirty-tree signal and use a non-quiet producer when a later command must inspect its output.

**Verification.** The original stub failed all 23 runner cases; the corrected implementation passed all 23. The source, scanner and test script also passed ShellCheck.

## 2026-10-29 — Probe replies and typed keys can arrive in the same read

**Evidence.** The composer PTY regression reproduced lost text before and after a device-attributes reply; a buffered Unicode CSI-u key initially reappeared as the literal `233u`. Split replies, bracketed paste, arrow keys, key releases, and terminal reacquisition are exercised by the same harness.

**Mechanism.** The probe stops at the response marker, separates recognized replies from earlier input, and hands buffered input to the key reader in order. The fallback decoder needs explicit CSI-u handling because its ordinary key parser does not decode every enhanced keyboard sequence.

**Generalizable rule.** Preserve input across terminal negotiation and test the actual key encodings used by the normal reader.

## 2026-10-29 — Asynchronous replies need ownership and read fences

**Evidence.** The replay, picker, rewind, fleet, subagent and configure regressions reproduced failures on `da6907cd51cd882cc4634e5ca78f59eb581992c0`. The session switch regression uses delayed and unanswered `shell.exec` calls; the fleet wire regression delays overlapping event probes; the subagent wire regression completes a child before its initial list. The generated event shapes are from Hermes `4d04303818b61bf3aa09278af48356315515965b`.

**Red runs.** With the affected production paths unchanged, `cargo test --locked -p hermes-client --test replay_source truncated_utf8_tail_keeps_complete_frames_but_complete_invalid_utf8_fails`, the `talaria-core` `picker_state`, `rewind_state`, `fleet_registry`, and `subagent_tree` regressions, `cargo test --locked -p talaria-app --test side_service delayed_shell_result_stays_with_its_originating_session`, and `cargo test --locked -p talaria-tui --test configure_render confirmations_stay_visible_over_a_full_proposal` each exited 101 on their reported failure. The unversioned rewind notification regression also failed before its read-start fence was added.

The first workspace run also hit the smoke harness's three-second startup deadline in `cleanup3::tab_closed_after_signal` while builds were contending; `RUST_TEST_THREADS=1 cargo test --locked -p smoke --test cleanup3 tab_closed_after_signal` passed in isolation. The workspace rerun limits test parallelism to reduce that contention.

The next workspace run passed that signal test but exposed a separate environment dependency: `NO_COLOR` suppresses crossterm's ANSI colors, so `appearance_flow::scrollback_and_streaming_cell_keep_their_theme` failed even in isolation. The isolated test passed with `NO_COLOR` unset; the final workspace and coverage runs use that environment because they assert color output.

**Passing runs.** The focused replay, rewind, picker, fleet, subagent, side-work, switch and configure suites passed. `env -u NO_COLOR RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=4 cargo test --workspace` passed 3,610 tests with 139 ignored. With the pinned Rustup toolchain selected, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` passed.

The coverage run's instrumented workspace tests passed, but its initial merge could not find LLVM tools in the Homebrew toolchain sysroot. Both compiler packages report the same pinned Rust commit and LLVM version. Running `cargo llvm-cov report --ignore-filename-regex /generated/ --fail-under-lines 80` with the Rustup toolchain merged the saved profiles and passed at 80.97% line coverage.

A later Rustup workspace rerun reached the unrelated `talaria-bench::sampling` CPU-percentage test but failed its over-80%-of-a-core assertion while the machine was heavily loaded; isolated reruns also failed that assertion. As the load eased, `RUST_TEST_THREADS=1 cargo test -p talaria-bench --test sampling` with the pinned Rustup toolchain passed. The earlier complete workspace and instrumented coverage runs both passed this test.

**Mechanism.** Per-session request counters, stale lists and reads started before notifications cannot identify the current work on their own. An unversioned notification additionally needs a read that started after the notification. A final incomplete log record must be removed before UTF-8 decoding, and a confirmation must remain outside the proposal scroll region.

**Generalizable rule.** Carry resource and operation identity through asynchronous replies, and retain evidence until a suitably fenced read or reconciliation covers it.

## 2026-10-29 — Allow signal-cleanup fixtures to reach their marker under load

The phase 3 smoke cleanup test missed its three-second startup marker under concurrent workspace checks, although its signal and cleanup assertions passed when the marker was reached. The adjacent phase 2 cleanup test already allows a longer startup wait.

Rule: bound fixture startup separately from the cleanup behavior being tested, with enough time for a busy host.

## 2026-10-29 — Terminal color tests need an isolated color policy

With `NO_COLOR=1`, the theme, automation and appearance terminal-emulator assertions failed because Crossterm suppresses color bytes even for explicitly colored styles and caches that policy process-wide. Their color assertions now run in isolated children; the appearance test also verifies no-color output.

Rule: control terminal color policy in a child process rather than changing global color state in parallel tests.

## 2026-10-29 — Width-only resize reflows the primary screen during an overlay

The Alacritty emulator regression `width_only_narrowing_clears_old_live_rows_with_and_without_overlay` reproduced duplicate live rows after narrowing from 100 to 80 columns at a constant height. The same reflow occurred while the alternate screen was open.

Rule: account for primary-screen live-row reflow on width changes even while an overlay is active.

## 2026-10-29 — Queue draft acceptance needs an acknowledgement

`queue_draft_clear_is_emitted_only_after_acceptance` and `busy_queue_shortcuts_keep_text_and_caret` cover a delayed queue operation and both draft shortcuts. Clearing on the key event loses the draft on refusal; deciding from an earlier view can also race with queue completion. `clearing_a_synchronized_draft_invalidates_pending_attachment_results` covers stale attachments after a successful clear.

Rule: clear an unchanged composer draft only after the reducer accepts it, and invalidate pending attachment results when it is cleared.
## 2026-10-29 — Rust cache identity includes compiler, mode and writer provenance

Evidence: `.github/actions/rust-cache/test_cache.py` exercises stale inputs, missing metadata,
PR save denial and release/coverage separation; the action pins official `actions/cache` v4.3.0.
Downloads are shared from successful default-branch push/schedule/dispatch runs; build objects
have separate role keys. Release tag writes remain tag-scoped. Installed tools, runtime profiles
and benchmark reports stay out of caches, and every original command runs after a hit or miss.
Release caching requires the event ref to match the resolved tag ref and the helper to exist;
branch-context release dispatches skip the helper and retain the full project and release checks.
The locked cargo-typify installation remains mandatory; no cached version string qualifies a tool.

Rule: bind disposable build caches to actual compiler, lockfile, platform and mode, restrict their
writers, and keep qualification independent of cache state.

## 2026-10-29 — Blocked terminal agents need explicit keys

**Evidence.** The installed `herdr` CLI contract rejects prompt submission to a blocked agent before any input is sent. The terminal-agent wire tests retain that rejection and exercise the operator-selected key sequence separately.

**Rule.** Use atomic prompt submission for follow-ups; answer a blocked terminal UI only through explicit, validated keys, and never report a rejected prompt as submitted.

## 2026-10-28 — Waiting work and an answered pause need durable evidence

**Evidence.** Offline runner regressions reproduce a missing completed-replay recording, invisible parallel waiters, and a false unanswered pause after ten seconds. CLI regressions cover replay with an empty gateway home and the plain discovery failure. The runner regression holds pause for twelve seconds, lets its active call settle, and checks both queued cancellation and unchanged gateway submission counts.

**Mechanism.** A call intent now precedes the admission wait, with one scheduler poll preserving queue registration order before asynchronous journal writes. The journal grammar permits a zero-turn skip after an intent, while still refusing a skip after session creation. This is a necessary journal-layer exception: the runner cannot expose waiting work by duplicating the durable backend's intent. On stop, the runner closes admission, cancels and awaits the engine, then drains prior intent writes and finishes only calls still waiting before gateway work. Periodic journal log heartbeats prove that the live control loop is holding its gate. The view confirms a pause after one quiet second, including when newly queued intents were written after the pause request. Completed replay creates and finishes the requested recorder without constructing gateway services, retaining exclusive-file creation. Missing-profile discovery errors retain their cause and add a gateway-not-found explanation. The live control fixture counts longer so interruption has an active turn to target; QA owns its live rerun.

**Generalizable rule.** Persist waiting work before blocking, distinguish local cancellation from uncertain external effects, and make control acknowledgements observable even when no work completes.

## 2026-10-28 — Journal completion can win a pending interrupt

**Evidence.** `progress_live::journal_settlement_reports_whether_completion_beat_pending_interrupt` fails against the previous reducer: a completed call arriving before the interrupt acknowledgment displays the stopped footer. The regression also checks that an interrupted failure retains the stopped footer.

**Mechanism.** Journal settlement now checks the terminal state and completed outcome before choosing the footer, matching receipt settlement. A completed call says `finished before stop`. The interactive harness prompt also keeps sequential searches and counting after the steered filename so QA can interrupt an active turn; that prompt change still needs a live QA drive.

**Generalizable rule.** Report the settled outcome, rather than inferring success from the control that was requested.

## 2026-10-28 — A journal poll needs its own interactive wakeup and profile

**Evidence.** QA's live workflow drive found an idle overlay missing pause, resume and abort updates, queued admissions refusing steer, and default-profile launches returning `not_found` for fixture sessions. `workflow_progress_settlement::idle_interactive_loop_consumes_journal_without_keypresses_or_animation` reproduces the missing wakeup with screen timers disabled; removing the workflow deadline makes it time out. `progress_races::bound_queued_admission_attaches_until_a_resume_observes_running` fails when attachment excludes queued rows. Local mock gateway connection tests verify the fixture profile ticket, reuse, inbound forwarding, discovery fallback and ticket-refusal handling.

**Mechanism.** Reducer ticks alone do not schedule the application loop. An open, healthy workflow view now arms a 250 ms deadline, initialized on open/reopen and advanced even while a disk poll is pending. Unchanged workflow ticks do not draw. A session-bound queued admission attaches and retries hydration after a pending snapshot, with one resume in flight per session; an unbound queued call does not attach. Workflow I/O resolves the manifest profile and keeps its own profile-scoped connection and event stream, independent of foreground link changes. Opening a workflow session also carries that profile into the normal session switch. Discovery failure retains the injected client seam; profile resolution, ticket and handshake failures remain visible. The pinned client exposes endpoint/profile ticket minting and `connect`/`handshake` plus `Client::start`, rather than a client-label argument or `Client::connect`.

**Generalizable rule.** Exercise the real idle loop, attach bound admissions before assuming they run, and carry the resource's profile through both effects and navigation.

## 2026-10-28 — Worktree provenance and Git output need different recovery rules

**Evidence.** Issue #270's independent `worktree_isolation` red run recorded 15
constructor-stub failures before implementation. The provider implementation passes
its creation, retained-edit, branch reattachment, lost-worktree, canonical-path and
concurrent-creation cases. Supplementary `worktree_recovery` checks apply the collected
binary patch to another worktree and compare committed, unstaged and untracked bytes.
The actual resolver also passes the isolated-folder and ordinary-folder checks.

**Mechanism.** A branch can survive its missing worktree folder; its sidecar's original
base must survive reattachment too. If both branch and folder are gone, a retained
sidecar distinguishes lost work from a never-created call. A plain directory can
inherit its parent's Git branch, so ownership must also confirm the worktree root. Trimming
Git path output can select a sibling repository when the actual folder ends with a
space; a real-Git regression uses a decoy sibling to prove only the line terminator
is removed.
Git common-directory paths
must be requested in absolute form. Worktree and untracked inventories use NUL
terminators where supported. The [Git 2.31 worktree manual](https://git-scm.com/docs/git-worktree/2.31.0)
only defines line porcelain; compatibility parsing checks real Git output and refuses
ambiguous newline paths rather than pruning from a partial match. A
`git diff --no-index` exit status of 1 means differences, including a new binary file,
and is not a failed collection.

**Generalizable rule.** Preserve provenance until the explicit destructive operation
finishes, and interpret Git exit codes and machine formats per subcommand.


## 2026-10-28 — Probe a held file lock with a separately opened handle

**Evidence.** On macOS with the pinned Rust toolchain, a second independently opened handle
for a file returned `WouldBlock` from `try_lock` while the first handle held the lock. Dropping
the first handle let the second acquire it immediately.

**Generalizable rule.** Exercise both the held and released states with separately opened
handles when testing file-only run discovery, and verify the same behavior on each supported platform.

## 2026-10-28 — A queued steer acknowledgement is not delivery

**Evidence.** `crates/talaria-app/tests/workflow_progress_live.rs`, `steer_stop_and_open_against_gateway`.

**Mechanism.** The ignored live test used to return after an empty local poll when the live requirement was set. It now connects only when the gateway release, the fixture profile, the signed-in provider, and the model are present, and otherwise it skips or panics before any success line. Steer is accepted only after the row says the text is queued, and the pass waits until a later agent event or receipt contains the steer token. Stop shows stopping, and the stopped sentence appears only after the journal records the interrupted turn and a failed call. Open resumes the existing session and must leave the turn-intent count unchanged. The gateway does not write that journal; the test writer records the settlement after the live receipt.

**Generalizable rule.** A live control passes only when later output, the journal settlement, or an unchanged journal shows the effect, not when the acknowledgement arrives.

## 2026-10-28 — An unfinished live check must not pass

**Evidence.** `crates/talaria-app/tests/workflow_progress_live.rs`, `steer_stop_and_open_against_gateway`.

**Mechanism.** The ignored live test had no connection and no steer, stop, or open checks. When the live requirement was set, it opened an empty local journal, polled it once, and returned. That poll succeeds without a gateway, so the requirement would have counted as a pass. The interim required mode stopped before any journal poll and said the live checks were absent; the subsequent full harness replaces that guard.

**Generalizable rule.** A required live test fails closed until it performs the live checks it names.

## 2026-10-28 — A missing record tag is reported only after earlier fields

**Evidence.** `crates/talaria-workflow/tests/progress_tree.rs`, `tail_holds_torn_bytes_and_refuses_corrupt`.

**Mechanism.** The journal reader deserializes version, sequence, and timestamp before the record tag. A finished line that has only version and sequence fails on the missing timestamp, so the missing tag is never the reason. The torn prefix now carries the timestamp and still has no newline, so the tail holds it. Closing that prefix leaves the tag absent, the reader rejects line 2, and the file bytes stay exactly what was written.

**Generalizable rule.** A probe for a missing later field has to include every earlier required field.

## 2026-10-28 — A completed call stores exactly one result

**Evidence.** `crates/talaria-workflow/tests/support/lines.rs` (`completed`), `fixtures/frames/p5-05-progress.jsonl`, and the `JournalReader::read_from` check in `crates/talaria-workflow/tests/progress_tree.rs`.

**Mechanism.** A completed call is valid only when the turn count is at most two and exactly one of the inline value and the blob reference is present. Writing both as absent serializes a completed object with no result, and the journal reader rejects that line as an invalid payload. The support helper and the recorded journal now store a concrete value and leave the blob reference empty. The replay helper imports the line module from the test crate instead of declaring the same file a second time.

**Generalizable rule.** A completed journal call stores one result, either inline or by reference, and a support file is declared once.

## 2026-10-28 — A progress journal is not a live gateway connection

**Evidence.** Workflow progress tests in `crates/talaria-workflow/tests/progress_live.rs`, `progress_tree.rs`, and `crates/talaria-tui/tests/workflow_view.rs`.

**Mechanism.** Live fixtures send an explicit connected input before replay-gap and steer effects. The steer acceptance sentence follows a queued gateway acknowledgement, and stop is issued only after that acknowledgement. A stale generation is a gateway failure on a control already sent: the first failure attaches, an attached generation retries that control once, and the second failure disables the row. A run-started record has no agent key, so the tail projection has zero agents. Full-width screen rows need a carriage return before the line feed, and painting the same revision twice is not a second frame. An empty journal draws the starting sentence.

**Generalizable rule.** Assert the acknowledgement the gateway actually returns, and do not invent a row or a frame the inputs did not produce.

## 2026-10-28 — Background attachment cannot stand in for a control retry

An offline reducer regression reproduced a second steer when an unrelated
attachment completed while the first steer awaited acknowledgement. Tracking
ready, refreshing, calling and settling separately prevents the duplicate;
`progress_races` pins the same boundary for steer and interrupt. Only an
attachment explicitly requested to refresh a pending control can retry it.

Rule: correlate asynchronous replies with the operation phase that requested them.

## 2026-10-27 — Workflow usage snapshots have two wire encodings and one cumulative scope

**Evidence.** At pinned Hermes revision `4d04303818b61bf3aa09278af48356315515965b`,
`gateway/session_usage.py` projects `session.usage` with `total_tokens`,
`prompt_tokens` and `completion_tokens`, while `tui_usage` exposes `total`,
`prompt` and `completion` for `message.complete.usage`. Both are session totals.
Journal `turn_settled.usage` is a per-admission receipt; its `session_cost` is
already a session total. The progress projection retains each admission once
and subtracts settled tokens for that session from any cumulative live value.

**Generalizable rule.** Normalize each event's own generated token fields, then
combine cumulative and settled scopes with a remainder, never by adding totals.

## 2026-10-28 — Workflow session totals need attempt-local cost deltas

**Evidence.** Hermes v0.22.4 at the contract pin exports the agent's running
session cost through `agent/turn_usage.py:239-252` and
`gateway/run_turn_runner.py:1318-1346`. The scheduler's real-journal tests fold
$0.01 then $0.02 as $0.02, $0.03 then $0.01 as $0.04, and a new attempt from
zero. They also price `0.0` with `unknown` from the original snapshot and restore
that same spend after the live roster's price changes.

**Mechanism.** Adding every session reading counts earlier turns again. A lower
reading signals a rebuilt agent; an unknown reading is not a known zero and must
leave the last known counter unchanged. Frozen prices make resumed journal folds
stable. The retry hook and journal fold also share settlement identities so one
rate-limit record cannot halve a lane twice.

**Generalizable rule.** Fold cumulative counters by attempt-local deltas, preserve
unknown readings explicitly, and replay durable accounting against frozen prices.

## 2026-10-27 — Live mutation replies and scheduled runs use distinct completion shapes

**Evidence.** Issue #362, Hermes v0.22.4 at the pinned revision. The handler in
`hermes_cli/web_routers/messaging.py` returns
`{"ok": true, "platform": "signal", "hot_served": false}` from
`PUT /api/messaging/platforms/{id}`. Live scheduled runs record
`end_reason = "cron_complete"` in the `state.db` sessions table, as booked by
`cron/scheduler.py`. The messaging request-shape test now checks the returned platform
identifier, and the cron verdict regression accepts this completion reason while rejecting
`cron_incomplete_no_output`.

**Mechanism.** The messaging decoder and its mock both treated the mutation's platform field
as a read object, so the mock hid a live string-to-object deserialization failure. The cron
verdict accepted only the generic `completed` reason and rejected a successful scheduler
completion. Reporting that failure before awaiting job removal left cleanup to a drop guard
that joins a second runtime's thread while the client still depends on the test runtime for
transport. The probe now awaits removal on the active runtime and disarms its guard before
reporting either verdict.

**Generalizable rule.** Match each mutation reply and subsystem completion value to its actual wire shape, and finish asynchronous probe cleanup before reporting a failing verdict.

## 2026-10-27 — Phase 4a smoke and acceptance runs: step timings, key-card input, and read-only effort hydration

**Evidence.** Issue #255 (`PH4A-ACC`, candidate `8b2fe42b1a93a412ca81536cd2ec0ddcd0346977`), `tools/smoke/src/steps4a.rs` and `docs/acceptance/v0.7.0/phase-4a-evidence.md`. Across the two back-to-back live runs (`AUTO-12` elapsed `42 s`, `AUTO-13` elapsed `39 s`, both well under the `900 s` deadline), all 17 steps passed with `cmp=0` on the `fixture` profile's configuration and key files (`startup` 1.3 s, `plain-answer` 3.8 s, `config-browse` 2.5 s, `config-invalid-input` 1.8 s, `config-secret-refused` 3.2 s, `providers-tabs` 1.6 s, `providers-key-masked` 1.7 s, `models-page` 2.4 s, `models-bad-preset` 2.8 s, `profiles-list` 1.9 s, `profiles-bad-names` 2.1 s, `doctor-overlay` 1.4 s, `quit` 1.1 s, `resume` 7.4 s, `profiles-cli` 1.2 s, `doctor-cli` 1.8 s, `no-gateway` 1.1 s). `herdr pane send-text` delivered the dummy key directly into the `/providers` key card without requiring bracketed paste, and each screen overlay closed back to the idle composer within 1–2 `Esc` presses using the `visible` read source (with `recent-unwrapped` used for the CLI steps 15–17). In Stage 3 (`P4-02 UAT-3`), replacing the `ollama-cloud` key inside `/providers` updated the profile's key file (`Saved the key for Ollama Cloud.`, `ready · 24 models · key …6291`) and answered a fresh session prompt without opening any configuration file.

**Mechanism.** Opening the session `/model` picker calls `models.list` (read-only), which hydrates the active model's default reasoning-effort badge (`medium`) in the status bar with zero `session.mutate` or `prompt.submit` frames. Meanwhile, Hermes `v0.22.4` `POST /api/providers/validate` (`hermes_cli/web_routers/config_env.py`) returns `ok: true` when an upstream provider responds with HTTP 429 (`Rate limited (key format looks valid)`), after which `/providers` saves the key on `Enter`.

**Generalizable rule.** Never press `Enter` inside a provider key card during a read-only smoke or agent test when the upstream validation endpoint treats rate-limit responses as valid; verify masking up to text entry and reserve key submission for the operator sitting.

## 2026-10-27 — A parsed JSON value forgets key order, so ordered maps must be encoded from typed data

**Evidence.** Issue #252, the Mixture of Agents save. Hermes stores the preset map in the order it receives it, and the page must send it in display order. `hermes_client::RestClient::put_json` takes a `serde_json::Value`, and the workspace's `serde_json` has no `preserve_order` feature, so a `Value` object is a sorted map: the presets went out alphabetically and the service test that read the body back as a `Value` could never see the display order. The fix sends `serde_json::to_vec(&MoaConfig)` through the crate-private `RestClient::request_encoded` (`crates/hermes-client/src/rest.rs`), and the test checks the order on the raw request bytes.

**Mechanism.** Without `preserve_order`, `serde_json::Map` is a `BTreeMap`, so any round trip through `Value` sorts object keys. A typed struct (or a `Vec` of pairs serialised as a map) keeps its field and entry order when it is encoded directly. Turning `preserve_order` on workspace-wide would also enlarge `Map` and push `rpc::CallError` over clippy's `result_large_err` limit.

**Generalizable rule.** When the receiver keeps a JSON object's key order, encode that object from typed data straight to bytes, and assert order on the bytes, never on a parsed `Value`.
## 2026-10-27 — A generated response can be stricter than a tolerant capability view

**Evidence.** At the pinned Hermes revision, generated plugin rows require a key and filesystem metadata, and generated catalog entries require a commit hash. The capabilities contract deliberately accepts a missing key as read-only and a missing commit hash as unknown. Decoding through the generated response type rejects those cases before the view can apply its rules.

**Mechanism.** A local typed method projection reuses the generated method name and request parameters while selecting a response type that retains only the documented fields. Secret setting values and filesystem metadata are discarded while decoding. Requests still use the native typed call path and its deadline.

**Generalizable rule.** Keep generated request contracts intact; when a view must tolerate incomplete responses, use a narrow typed response projection and discard sensitive fields before state sees them.

## 2026-10-27 — A capability name is a display label, not always a mutation identity

**Evidence.** Hermes plugins can share a display name across category folders. The pinned toggle interface accepts a key, while removal resolves a name. The capabilities reducer checks the selected plugin's key for toggles and refuses ambiguous removal names.

**Mechanism.** Selecting a row by its display name can address the first matching plugin rather than the row the operator selected. Keeping the selected key through the operation also ties its pending marker and read-back to the intended row. Display sanitization stays separate from the original identifiers used in requests.

**Generalizable rule.** Preserve the server's mutation identity through selection and read-back; never substitute a sanitized or non-unique display label.

## 2026-10-26 — A successful settings reply does not establish the saved value

**Evidence.** The configuration routes at the pinned Hermes revision normalize model values and deep-merge explicit settings. The settings reducer tests exercise a successful write followed by an unchanged, adjusted, missing, or differently typed read-back. The mock merge test also verifies that writing a value equal to its default leaves it explicit in the raw configuration.

**Mechanism.** A successful HTTP reply describes the handler outcome. It does not prove that every requested key became the effective value. Reading both effective and raw configuration after the write establishes the actual value and its origin. A transport failure after bytes were sent cannot establish whether the write happened, so it needs the same read-back rather than a repeated write.

**Generalizable rule.** Classify each written setting from a fresh read-back; never turn a successful response into a saved badge or treat a default value as an absent override.

## 2026-10-26 — Sensitive command history must be filtered before persistence

**Evidence.** The settings command tests include secret assignments with invalid quoting and the ambiguous multi-word searches `key binding` and `token count`. The application history test verifies that refused secret-shaped command input never enters the saved history or its in-memory search snapshot.

**Mechanism.** Command parsing can fail before dispatch, and forgetting composer recall after submission cannot undo a line already appended to disk. The same raw-input secret check runs before persistence and before syntax parsing; the composer removes only the exact newest submitted line.

**Generalizable rule.** Reject sensitive input at every persistence boundary before parsing can short-circuit its normal handler.

## 2026-10-26 — The gateway socket does not cover configuration; the dashboard REST routes do

**Evidence.** Exploration #249, live probe `crates/hermes-client/tests/live_config_surface.rs` against Hermes v0.22.4 on the `fixture` profile, recorded in `fixtures/configuration-surface/matrix.json` and `docs/analysis/2026-10-26-hermes-configuration-surface.md`. Canonical `config.get key=display.skin` and `config.set key=display.skin` both gave 4001 `invalid_params` (rows C06, C08); `GET /api/config?profile=fixture` answered in 4 ms (C15); `PUT /api/config` with one key wrote it, the next read showed it, and a second `PUT` restored the file byte for byte (C19, digest unchanged). One credential-shaped leaf came back unmasked (C15). The REST rows could not use `mint_ticket`'s ticket: its secret is crate-private (`Ticket::expose` in `crates/hermes-client/src/ticket.rs`).

**Mechanism.** The canonical authority's `config.get` and `config.set` serve a fixed list of presentation and session keys (`gateway/session_config.py:91-111`, `gateway/session_tui_config.py:45-114`), and refuse anything else before a read or a save. The dashboard routes on the same loopback listener read and deep-merge the whole `config.yaml`, behind a single-use, 30-second `native-http` ticket from the control socket, and do no redaction (`hermes_cli/web_routers/config_env.py:80-156`).

**Generalizable rule.** A protocol method named like the thing you need (`config.get`) is not proof it covers the thing; probe one representative key on each transport before designing a phase on it.
## 2026-10-26 — Two different parked_profiles fields explain different failures

**Evidence.** At the pinned Hermes v0.22.4 revision, `gateway/run_bootstrap.py` reports
`identify.parked_profiles` as a name-to-reason map. `hermes_cli/web_routers/status.py` reports
the same field name as a list of profiles carrying the operator's stopped marker.

**Mechanism.** Runtime parking means the gateway tried and could not serve a profile; the host
status list means its service was deliberately stopped. Combining the shapes loses that distinction.

**Generalizable rule.** Join profile sources by their semantics and preserve classification precedence.

## 2026-10-26 — SOUL.md line endings are normalized by describe, not by the editor

**Evidence.** At the pinned Hermes revision, `tui_gateway/methods_profiles.py` reads the soul
with Python text mode and writes configured soul text with `write_text`. Text-mode reads turn
carriage-return line endings into line feeds; a carriage return sent in a configure call is retained.

**Mechanism.** Composer cleaning would change an edited soul again. The raw profile editor instead
writes and reads the exact UTF-8 bytes provided to it, and the save guard compares the fresh soul
against the base that Hermes originally returned.

**Generalizable rule.** Preserve editor bytes at the client boundary and document upstream normalization.

## 2026-10-26 — Herdr's recent text repeats older lines after Talaria leaves the screen

**Evidence.** The first live runs of `smoke run --suite phase3` (`tools/smoke/src/steps3.rs`) on Herdr 0.9.4 against the test gateway. Run one failed `fleet-quiet` with `talaria fleet list exited with code 1`: the new tab's shell had no `HERMES_HOME`, so it asked the default Hermes home. Run two failed `quit` with `/quit ended talaria with exit code 1` while the capture still showed Talaria's composer, and the capture held the whole shell history twice. Run three failed `quit` after `open-in-pane`: the overlay was still open, its filtered list hid the `(here)` row, `/quit` went into the fleet filter, and the submit fallback's Enter opened the selected session (`Now showing "Reply with ok #25"`). A hand probe in a throwaway tab confirmed that Enter in the filter keeps it, `o` prints `Opened "<title>" in a new Herdr pane.` and leaves the overlay open, Ctrl+C closes the overlay, and a single Ctrl+C on the main screen only arms `Press Ctrl+C again to exit`. Run four passed all twelve steps, and a direct run printed `SMOKE_RESULT: PASSED (elapsed 47 s)`: `bg-launch` 0.6 s, `worktree-launch` 0.8 s, `fleet-list` 6.3 s, `needs-you` 18.7 s.

**Mechanism.** When Talaria leaves the alternate screen, Herdr's `recent-unwrapped` read can return earlier scrollback a second time, so the count of `SMOKE_EXIT:<n>` lines grows without a new exit, and the last one is an old code. A new marker proves that Talaria ended only once the binary has also left the pane's foreground. The suite now checks both while Talaria or `attach` holds the pane, exports the caller's `HERMES_HOME` on its first shell line, and treats the overlay as open while its `Fleet · ` title line shows.

**Generalizable rule.** After a full-screen program has run in a pane, a count of lines in Herdr's recent text is not a clock; pair a new marker with a process fact (the foreground) before believing it.

## 2026-10-26 — Phase 3 smoke stage 0 accepted the keys and kept a background session listed

**Evidence.** Issue #248, on the integrated builds for issues #239 through #246 (commit `712d752f`), in a throwaway Herdr 0.9.4 tab of 169 columns by 44 rows. `herdr pane send-keys` exited 0 for `alt+a`, `alt+s`, `shift+p`, `shift+x`, `ctrl+s`, and `o`. None of those names was refused. With nothing pending, `alt+a` drew `Nothing in the background needs you.` and `alt+s` opened the subagent panel. `shift+p` and `shift+x` were accepted and inserted the characters `P` and `X` into the composer. `ctrl+s` was accepted and did not submit. `o` in the composer inserted `o`. Escape did not clear that draft; backspace did. In the fleet overlay, `o` opened a new pane and the notice was exactly `Opened "(untitled)" in a new Herdr pane.` A `--bg --no-ensure` launch of `Reply with only the word ok.` returned status `launched`, and the session was already `idle` on the first fleet poll. `talaria fleet list --profile fixture --json` still listed it 300.1 seconds later, and the first 8 hex digits after `local-` matched exactly one row. `/fleet` showed that row. `talaria attach --no-ensure --profile fixture` on that prefix opened it: the banner started `── Resumed:` and no line said that several sessions match. Both the visible viewport and recent-unwrapped scrollback showed the overlays, the Resumed banner, and the open-pane notice. This journal has no entry that says a Talaria read source lags. The throwaway tab and its panes were closed. The finished idle session was left listed, which is the persistence this check measured.

**Mechanism.** Herdr accepts those key names. Talaria treats `shift+p`, `shift+x`, and `o` as actions only inside the overlay that owns them; in the composer they are ordinary characters, and Escape does not clear a draft. The fleet text renderer prints group headers in the order Needs you, Working, Failed, Done, Idle, and skips an empty group, so the busy fixture is `NEEDS YOU (1)`, `WORKING (2)`, `DONE (3)`, `IDLE (4)` with no Failed group. The public-safety scan reads the token after `--profile` as a profile name and allows only `default` and `fixture`. The binary's attach next step prints `--profile <name>`, and the unserved sentence prints `run without --profile to see them`, which the scan reads as the name `to`. The fixtures say `--profile fixture` and `run without --profile, to see them`. The pinned substrings `profile "nosuch" is not served by this gateway` and `talaria: no session matches` are unchanged. Other live sentences are longer than those pinned substrings: the empty subagent panel continues after `No subagents in this session yet.`; the unknown `/agents` option is drawn with a leading middle dot; `/bg` with no prompt prints a usage sentence that starts `Usage: /bg <prompt>` and does not start a task; the deny choice is `› 1. deny`; one waiting session is `⚑ 1 needs you` and two are `⚑ 2 need you`.

**Generalizable rule.** A Herdr key name that `send-keys` accepts is not a refusal, even when the composer inserts the character because nothing is pending. Before a screen fixture is committed, the token after `--profile` must be `default` or `fixture`, including an English word the scanner can mistake for a name.

## 2026-10-26 — Hermes has no git remote procedure call

**Evidence.** Issue #245's specification: at Hermes v0.22.4 Desktop's review pane runs git and `gh` in its Electron main process through IPC handlers (`apps/desktop/electron/git-ipc.ts:67-105`), and the REST routes `/api/git/review/*` (`hermes_cli/web_routers/git.py:125-197`) exist only for Desktop on a remote gateway. The gateway contract has no git or review method. Talaria's review runs git through `crates/talaria-app/src/review/git_ops.rs` and `gh` through `crates/talaria-app/src/review/gh.rs`.

**Mechanism.** Hermes treats work on the operator's machine (files, git, browsers) as the client's job; the gateway only owns sessions. A local client that waits for a git method waits forever, and the REST facade would add a second authenticated client and blank the operator's global git configuration.

**Generalizable rule.** When Hermes's own client does machine work outside the gateway, Talaria does it locally too.

## 2026-10-26 — A one-shot needs the session's own route

**Evidence.** Issue #245's specification: `gateway/session_llm_oneshot.py:208-230` (`_session_runtime`) borrows a session's model only when it has a resident agent or a launch policy whose route resolves; otherwise `run_oneshot` uses the auxiliary backend, which can be another provider, and the `{text}` reply cannot show which model answered. `session.info` (`gateway/session_local.py:406-419`) reports `lazy`, `cwd` and `model`, the same signs. The recorded `fixtures/frames/review-session-info.jsonl` shows a fresh session as `lazy: true` with a `cwd`, which still drafts with its own route.

**Mechanism.** `llm.oneshot` with a `session_id` is a request, not a guarantee: the binding falls back silently. The draft would carry the operator's diff to a provider the session never used.

**Generalizable rule.** Bind a one-shot to the session whose data it carries, and check that the session has its own route before sending.

## 2026-10-26 — An empty clone has no origin/HEAD

**Evidence.** Issue #245's specification (git fact checked on git 2.55.0) and test `review_git::refuses_default_branch_and_detached`: cloning an empty bare repository and pushing `main` leaves `refs/remotes/origin/HEAD` unset, while `git ls-remote --symref origin HEAD` still names the default branch. The guard in `crates/talaria-app/src/review/git_ops.rs` (`run_action` for a push) resolves it in full and refuses before spawning `git push` when it stays unknown.

**Mechanism.** `origin/HEAD` is set by `git clone` only when the remote already had a default branch to report; a repository that was empty when cloned never gets it, so a default-branch guard built only on it lets every branch through.

**Generalizable rule.** A safety guard that cannot find its reference fails closed.

## 2026-10-26 — numstat runs textconv drivers

**Evidence.** Test `review_git::diff_never_runs_attribute_drivers` (a `.gitattributes` diff driver whose `textconv` writes a marker file) and the specification's observation on git 2.55.0: `git diff --numstat` ran the driver, and only `--no-textconv` stopped it; a configured `core.fsmonitor` ran on `git status` until `-c core.fsmonitor=false` was added.

**Mechanism.** numstat computes a diff to count lines, so it goes through the same diff driver machinery as a printed patch. A repository the agent can write may name any program there.

**Generalizable rule.** Put `--no-ext-diff --no-textconv` on every `git diff`, not only on the ones that print a patch, and pin `core.fsmonitor=false` on every git call.

## 2026-10-26 — session.create with a title resumes an existing session

**Evidence.** Issue #241's specification (fact 3): at Hermes v0.22.4, `gateway/session_controls.py:419-430` first resolves a create-time `title` as an existing session id or title (`resolve_titled_session(..., missing_ok=True)`) and resumes that session when it finds one; titles are also unique, so a clash is refused `admission_conflict` (`:444`, `:479-480`). The background launch's parameter builder (`crates/talaria-app/src/bg/wire.rs`) never names the key, and the launch wire test asserts it is absent from every frame.

**Mechanism.** The create handler treats the title as a lookup key before it treats it as a label, so a launch named after an old task would quietly append its prompt to the old session instead of starting a new one.

**Generalizable rule.** Never send `title` on `session.create`; rename the session after it exists.

## 2026-10-26 — Hermes sweeps .worktrees/ and archives idle trees

**Evidence.** Issue #241's specification (fact 20): `hermes_cli/worktree_sweep.py:246-306` and `hermes_cli/worktree_ops.py:957-1264` sweep `<repo>/.worktrees/` when `hermes -w` starts there and every 6 hours from cron for registered repositories. Trees named `hermes-*` may go after 24 idle hours, others (Talaria's `talaria-*`) after 72; an idle tree with changes is archived to `refs/hermes/archive/<tree>` first. A background approval nobody answers fails closed after `approvals.timeout`, 300 s by default (fact 16).

**Mechanism.** Talaria puts its trees where Hermes's own `-w` and Desktop do, so Hermes's tooling sees them; it does not lock them, because a lock whose reason does not start with `hermes ` counts as dead.

**Generalizable rule.** Keep Talaria's trees under `.worktrees/talaria-*`; an archived one comes back with `hermes worktree restore talaria-<name>`.

## 2026-10-26 — info.cwd and symlinked folders

**Evidence.** Issue #241's specification (fact 25): `gateway/session_policy.py:432-434` keeps the create-time `cwd` string unresolved and `gateway/session_local.py:415` copies it into the snapshot's `info.cwd`. On macOS a temporary folder under `/var` is a link to `<path>`, so a string comparison of the folder sent and the folder reported can fail for the same directory. `compare_cwd` in `crates/talaria-app/src/bg/service.rs` canonicalises both sides. Live test 52 (`live_bg_worktree_isolates_edits`, 2026-10-26, Hermes v0.22.4) printed `<tmp>/repo/.worktrees/talaria-live-probe` for both the folder sent and `info.cwd`, under macOS's `<path>` form: the launch canonicalises its folder before sending it, so Hermes echoes the canonical string.

**Mechanism.** The folder check fails closed (a mismatch abandons the launch before the prompt is sent), so it must not mistake one directory reached two ways for two directories. Separately, a create whose reply is lost twice may still have made a session Talaria never learned the id of; closing the connection detaches it without an end reason, and it stays listed as an empty idle session.

**Generalizable rule.** Compare folders after `canonicalize` on both sides, never as strings.

## 2026-10-26 — An advertised child id is not proof of resumability

**Evidence.** In the isolated gateway's attach acceptance run, the agents panel supplied a
`child_session_id`, but resuming it on its owner's profile returned `not_found` during execution
and after completion. Read-only cross-profile lookup also found no session. The fleet pane
acceptance scenarios passed independently on ordinary sessions.

**Mechanism.** Subagent identity, canonical session authority and pane admission are separate
contracts. An `Opened` pane outcome acknowledges the typed command, not successful startup.

**Generalizable rule.** Verify canonical resumability separately from a subagent id or pane admission.

## 2026-10-26 — An empty attached session still needs its resumed heading

**Evidence.** The live attach probe opened successfully but its five-second marker check failed.
The pure history helper omits a heading when there are no final cells; the new
`empty_attached_session_announces_its_title` regression reproduced that failure.

**Mechanism.** History presence cannot distinguish a new session from an existing empty one.
The application now uses the explicit resume launch mode to commit that heading.

**Generalizable rule.** Acknowledge an existing attachment independently of its history size.

## 2026-10-26 — Herdr's pane split takes no command

**Evidence.** The installed Herdr's `pane split --help` accepts direction, folder and focus
options, with no command argument. `pane run --help` accepts the new pane id and command text.

**Mechanism.** Splitting returns the new pane id in JSON; a second call types the quoted attach
command and Enter. Successful typing acknowledges admission, rather than proving startup.

**Generalizable rule.** Split, read the pane id from JSON, then run; verify startup separately.

## 2026-10-26 — Hermes resolves `local-` plus 16 hex itself

**Evidence.** Hermes v0.22.4, `gateway/session_controls.py` lines 570 to 577 at the pinned
commit, resolves that short form before session authorization, leaving ambiguous or absent
prefixes to the usual not-found handling.

**Mechanism.** A unique short id can open an older session absent from a bounded listing,
but it carries no profile identity.

**Generalizable rule.** Pass a short id through only when one profile is in scope.

## 2026-10-26 — Only attached viewers can reply or answer

**Evidence.** Hermes v0.22.4 `gateway/session_controls.py` lines 747 to 767: `prompt.submit` refuses `permission_denied` when the session is not attached on the calling connection; `approval.respond` and `clarify.respond` refuse callers that are not subscribers (`gateway/session_authority.py` lines 986 to 998). `session.interrupt` needs no attachment but needs the current `execution_generation`, which only the resume snapshot and the session's events carry (lines 861 to 888). The fleet view's peek (issue #240, `crates/talaria-app/src/peek.rs`) therefore attaches with `session.resume` before any reply, answer or stop; live tests 44 to 46 replied, denied an approval and stopped a turn this way on the pinned gateway.

**Mechanism.** Hermes ties writing to a session to being one of its viewers. The fleet registry stays read-only (it never attaches), so acting on a session is a separate, explicit attach that costs the whole history.

**Generalizable rule.** Attach with `session.resume` before replying, answering or stopping a background session; never attach from a list or a cursor move.

## 2026-10-26 — Never refuse a server request on a secondary connection

**Evidence.** Hermes v0.22.4 `gateway/session_server_requests.py` lines 1 to 10, 67 to 93 and 134 to 175: a server request is written to every transport attached to the session, the first answer settles it for every viewer, and an `error` answer settles it as an empty value the agent reads as a skip. The canonical owner writes requests whatever a connection declared in `client.capabilities` (the capability check exists only in the legacy `tui_gateway`). The peek link ignores every kind it cannot show (`Responder::ignore`, which writes nothing) and shows only the masked kinds; `crates/talaria-app/tests/peek_wire.rs::peek_link_never_refuses_server_requests` sends `theme.pick`, a batch `clarify` and `approval` and sees no answer frame.

**Mechanism.** On a connection that is not the session's main viewer, a refusal is not a local "not supported": it is an answer, and it wins for everyone. A request that nobody answers waits for its own timeout (120 s for `sudo` and `secret`).

**Generalizable rule.** On any connection that is not the session's main viewer, ignore server requests you cannot show; an error answer skips them for everyone, and declaring no server requests does not stop them arriving.

## 2026-10-26 — Queued prompts after a stop

**Evidence.** Hermes v0.22.4 `gateway/session_authority.py` lines 861 to 888 (interrupt), 1178 to 1215 (the drain loop) and 1103 to 1125 (claim): `session.interrupt` checks the generation, hard-cancels the running agent and ends its delegations, and the drain loop then claims the next queued admission. Live test 46 (`crates/talaria-app/tests/live_fleet_view.rs::live_stop_from_fleet`) queued `Reply with the single word: after-stop` behind `sleep 60 && echo too-late`, stopped the turn, saw it end `interrupted` and printed `QUEUED_AFTER_STOP: started`.

**Mechanism.** The admission queue is the session's, not the turn's; only the messaging `/stop` path cancels queued rows.

**Generalizable rule.** `session.interrupt` stops one turn, not the queue: say so wherever a stop is confirmed.

## 2026-10-26 — Dropping a link's event receiver ends the link

**Evidence.** The first fleet view wire runs failed with replies reported as `connection dropped`. The peek worker took the peek link's event receiver once per job, and the second take swapped in an empty channel and dropped the real receiver; `fleet_view_flow.rs` failed the same way when a test helper returned the link but not its receiver. Taking the receiver once per link (`PeekService::take_events`) and keeping it alive fixed both.

**Mechanism.** `hermes_client::liveness::Link` emits every event to its channel; when the receiver is gone the link task stops and the client's calls end as unknown outcomes.

**Generalizable rule.** Keep a link's event receiver alive for as long as the link is used, even when nothing reads its events.

## 2026-10-26 — subagent.list omits queued children

**Evidence.** At the pinned Hermes v0.22.4 revision, `tools/delegate_tool.py` emits
`subagent.spawn_requested` before `_run_single_child` registers the child in
`tools/delegate_tool_child_run.py`. The authority's `gateway/session_ancillary.py`
projects only registry records. The subagent tree tests keep queued rows across empty lists.

**Mechanism.** A queued child can exist in the event stream before it exists in the registry.
Two absent successful lists retire only running rows as having an unseen result; queued rows
instead expire after ten minutes without an event.

**Generalizable rule.** A queued child's absence from a registry snapshot does not prove it ended.

## 2026-10-26 — subagent pause is gateway-wide

**Evidence.** At the pinned Hermes v0.22.4 revision, `gateway/session_tui_ops.py`
`pause_delegation` calls `tools.delegate_tool_registry.set_spawn_paused`, which updates one
module-level flag. The handler documents that it covers every chat on the shared gateway.

**Mechanism.** `delegation.pause` blocks new `delegate_task` spawns for all sessions and profiles;
it leaves running children alone. Talaria asks before pausing and names that scope in the panel.

**Generalizable rule.** Confirm a gateway-wide change with gateway-wide wording.

## 2026-10-26 — Hermes signals session changes, not session liveness

**Evidence.** Hermes v0.22.4 `tui_gateway/change_watcher.py` lines 189 to 197 and 378 to 428: `sessions.changed` is a digest of the session table, checked every 0.5 s and broadcast at most once per 2 s, and it leaves out activity heartbeats ("Liveness comes from session.active_list"). An approval opening changes no session row, so it never moves the digest. Hermes Desktop polls `session.active_list` every 1.5 s without change events and every 30 s with them (`apps/desktop/src/app/contrib/hooks/use-background-sync.ts` lines 683 to 698). The fleet registry (issue #239, `crates/talaria-app/src/fleet/service.rs`) polls liveness every 2 s for profiles with a waiting or working session and every 4 s, spread, for the others; live test 50 measured needs-you latencies of 525 ms, 720 ms and 659 ms (95th percentile 720 ms) against the 5 s budget.

**Mechanism.** A session that starts waiting on an approval is still `running` in the table; only `session.active_list`, which reads the pending controls, reports `waiting`. Two gaps remain upstream: a session blocked on a sudo or secret prompt reads `working`, because those prompts are not in the pending controls Hermes lists (`gateway/session_pending_controls.py` lines 1 to 5); and an approval answered between the liveness read and the `approval.pending` read of a first observation shows a brief `waiting for an answer` item that the next liveness read removes.

**Generalizable rule.** Poll `session.active_list` for waiting sessions and refetch the lists on `sessions.changed`; never wait for a change event to learn that a session needs the operator.

## 2026-10-26 — Reading a session that is not live restores it

**Evidence.** Hermes v0.22.4 `gateway/session_authority.py` lines 180 to 205: `session.events.since` authorizes through `authorize`, which restores a session missing from the authority's live set from the store; the dispatcher runs `adopt_before_restore` first for either `session.events.since` or `approval.pending` (`gateway/session_controls.py` lines 282 to 291). The fleet service sends both reads only for a session id in the latest successful liveness reply of its profile on the current connection (`FleetTask::guard`), and the mock gateway's non-live counter stays 0 in `crates/talaria-app/tests/fleet_wire.rs::never_reads_a_session_that_is_not_live`.

**Mechanism.** A read that looks side-effect free is an attach in disguise when it names a session the authority has let go: the restore cancels Hermes's own housekeeping for that session. A session that closed between two polls is therefore marked done with an unknown outcome instead of being probed.

**Generalizable rule.** Read only session ids the latest liveness reply listed, on the connection that reply came from.

## 2026-10-26 — sessions.changed for sibling profiles

**Evidence.** Live test 52 (`crates/talaria-cli/tests/live_fleet.rs::live_sessions_changed_sibling_report`) against the pinned gateway (Hermes v0.22.4, the operator's test gateway): a host-scoped connection whose ticket names `default` received `sessions.changed` within 6 s of a `fixture` session being created on another connection. It printed `SESSIONS_CHANGED_SIBLING: seen` in all four full runs on 2026-10-26.

**Mechanism.** The change watcher's digest covers the homes the gateway serves (`tui_gateway/change_watcher.py` lines 278 to 289), and session-less broadcasts reach every WebSocket transport registered after `gateway.ready`, whatever its profile (`tui_gateway/server.py` lines 747 to 779). The question left open in the unit specification (whether a served profile other than the launch home moves the digest) is answered yes for this gateway.

**Generalizable rule.** One host-scoped fleet link hears list changes for every served profile; the 4 s cold poll stays, because no change event announces a session that starts waiting.

## 2026-10-26 — A test connection's buffered events answer the wrong turn

**Evidence.** Live test 51 (`live_finished_turn_outcome`) first failed with "the interrupted turn was not reported interrupted". Instrumenting the outcome probe showed Hermes stored the second turn as `message.complete` with status `complete` at generation 2, and the test had sent `session.interrupt` for generation 1 thirty milliseconds after the first turn ended. The test's own connection created the session, so the first turn's `message.start` and deltas were still queued on it; the loop that waited for "the first delta" of the second turn took one of those. Draining the queue before the second submit, and accepting a delta only after a `message.start` of a newer generation, made the test pass in consecutive runs; the registry's report had been right each time.

**Mechanism.** An attached connection buffers every event of its session until read; a test that reads only at checkpoints holds stale events, and an interrupt naming a finished generation is accepted as a no-op.

**Generalizable rule.** Before reacting to "the next" event of a turn on a connection that has been ignoring its inbound stream, drain the stream and match the turn's generation.


## 2026-10-25

### Terminal pane zoom toggles and server-side session auto-titling during Phase 2b live acceptance

**Evidence.** `crates/smoke/src/scenarios.rs` (`phase2b` suite), `crates/talaria-tui/src/app.rs`, and the Phase 2b live acceptance run on candidate `5fc036e` (issue #238). Across the two back-to-back `phase2b` smoke runs, all 15 steps passed in 72 s and 75 s against the 1500 s budget (`startup` 4.1 s and 4.4 s, `context-empty` 0.0 s, `permission` 0.6 s, `model-picker` 1.4 s and 1.5 s, `model-refusal` 0.3 s and 0.6 s, `rewind` 17.6 s and 17.1 s, `plain-answer` 4.3 s, `steer-idle` 4.3 s, `context` 0.3 s, `hermes-commands` 0.6 s, `rename-export` 0.3 s, `queue` 35.8 s, `cd` 0.3 s, `quit` 0.3 s, `headless` 2.1 s). Herdr accepted `shift+tab` for permission-mode cycling and `alt+p` for opening the model picker. Live overlays (model picker, session picker, rewind screen, context viewer, and status line) required `visible` reads, whereas committed transcript notices and markers required `recent-unwrapped` reads. During the multi-pane source scenarios, two environment behaviors surfaced: calling `herdr pane zoom --pane <id>` without `--on` toggled tab zoom off when a second helper pane opened, shrinking the terminal width from 164 columns to 54 columns and wrapping long export and rollback notices mid-token; and Hermes v0.22.4 emitted an asynchronous `session.title` event after the first assistant turn that replaced an early manual `/rename` title unless the rename ran after the initial turn settled.

**Mechanism.** `herdr pane zoom` defaults to `--toggle` when neither `--on` nor `--off` is passed; in a tab that already has one zoomed pane, zooming a newly split second pane without `--on` unzooms the entire tab so every split shares the terminal width. Separately, Hermes v0.22.4 runs a background auto-titler on the first turn of an untitled session and broadcasts `session.title` when it finishes, and evaluates `/goal` locally via `session.control.update` rather than emitting an older `status.update` verdict frame.

**Generalizable rule.** Always pass `--on` (and `--off` before closing) when zooming a terminal pane in a multi-pane test harness, strip line-wrap whitespace when matching long filenames or usage notices in terminal captures, and wait for the initial turn's auto-title to settle before asserting that a manual session title persists across a resume.

### Prompt card focus debounce drops automated keys sent immediately after a card opens, and inner tmux scrollback is invisible to outer pane reads

**Evidence.** `crates/talaria-tui/src/prompts/stack.rs` (`PromptStack::sync`, `PromptStack::ready`, `PromptStack::handle_key`, lines 224 to 260), `crates/talaria-cli/src/run.rs` (`commit_lines`), `crates/talaria-app/src/attachments.rs` (`DropRefused`), and the Phase 2a live acceptance run on candidate `5fc036e` (issue #229). In the back-to-back Phase 2a smoke runs, the 21 steps completed in 149 s and 144 s against the 1800 s ceiling (`startup` 7.3 s, `plain-answer` 5.7 s, `tool-shell` 10.9 s, `tool-edit` 9.5 s, `palette` 2.5 s, `mention` 5.6 s, `shell` 1.1 s, `btw` 1.8 s, `pager` 1.3 s, `history-search` 0.4 s, `editor` 2.7 s, `theme` 0.1 s, `pane-state` 7.3 s, `checklist` 50.1 s including the full 30 s shell sleep during which both `Ctrl+T` checks ran, `quit` 0.3 s, `resume` 10.8 s, `tmux-pane` 5.5 s, `paste-collapse` 5.0 s, `file-drop` 4.9 s, `paste-editor` 16.5 s, `tmux-quit` 0.6 s). During the live source scenarios, two harness-to-terminal interactions surfaced: first, sending `Esc` within 70 ms of an approval card reporting `blocked` to Herdr left the card open on screen; second, pasting a `.bmp` path into a `tmux` session attached inside a Herdr pane committed `Hermes accepts PNG, JPEG, GIF and WebP images.` to the inner `tmux` history while outer `herdr pane read` captures did not show the line.

**Mechanism.** Whenever an approval, clarification, or secret card opens or changes identity while the composer is empty, `PromptStack::sync` sets `focused_at = Some(now)` and `PromptStack::ready` drops every non-`Ctrl+C` key for 250 ms (`FOCUS_DEBOUNCE`) so fast typing at the end of a prompt cannot accidentally answer a newly arrived card. Because `herdr agent report-status blocked` finishes in tens of milliseconds, an automated test that sends `Esc` as soon as it sees `blocked` or the card text lands inside the 250 ms window and has its key swallowed. Separately, an inner `tmux` server owns its own screen grid and scrollback buffer and paints only its current viewport into the outer Herdr pane; when Talaria commits a single-line notice above the live region inside `tmux`, `tmux` scrolls that line into its own history, where `tmux capture-pane -p -S -` reads it directly while outer terminal scrollback never receives the scrolled row. Finally, a `tmux` server started from a Herdr shell inherits `HERDR_ENV`, `HERDR_PANE_ID`, and `HERDR_BIN_PATH` in its global environment unless the launch script unsets them.

**Generalizable rule.** Wait past the 250 ms focus-debounce window after a prompt card renders before sending an automated answer key and verify that the card closed; when driving an inline terminal client inside `tmux`, read committed scrollback lines from `tmux capture-pane -p -S -` on the inner session and unset outer multiplexer variables in the launch wrapper.

### Features that pass their own tests still break where one feeds the other

**Evidence.** The stage 2 live acceptance of candidate `76de801` (#229, #238), and an audit of its rows against the code, found six defects where two features meet, each feature passing its own tests:

- `crates/talaria-tui/src/theme/cells.rs` (`ThemedCells`), which draws every committed cell on the live screen, had no arm for Hermes command cells, so they fell to the plain renderer: `/yolo` showed `**ON**` and `/loop` showed `\<prompt\>`. The Markdown renderer for them, `hermes_command_lines`, was reached only through `MarkdownCellLines`, which the live screen does not use; its unit tests called it directly.
- `crates/talaria-cli/src/run.rs` (`tool_cells`) built the scrollback tool renderer with `expand_hint: None`, so a cut preview never named the transcript key. The tool cell renderer had the option and the key map owned the key; nothing joined them.
- The Ctrl+R history search loaded its entry with `Composer::load` and left the report to the generic draft check, which sends `recalled: false`. A paste placeholder in the entry therefore stayed plain text; only Up-arrow recall set `recalled`.
- `TuiScreen.reported`, the draft the loop last heard about, changed only on key paths. A paste burst flushed by the composer timer reaches the loop through `draft_snapshot` in `crates/talaria-app/src/app.rs`, so the next Tab found a stale copy and sent a draft edit ahead of the completion key, which closed the `@` list first.
- Shift+Tab and `/permissions` write and read the session bypass, the same `config.get yolo` value the standing automation row shows, but only a typed `/yolo` read the row's value again. The "⚠ YOLO" row and the `approvals:` segment disagreed until the next `/yolo`.
- `crates/talaria-app/src/app.rs` (`AppState::new`, `run`) gave the session-action ledger and the model reducer's ledger the same bare launch id, so `/rename` and then `/model` in one session both sent `session.mutate` with request id `<launch>-m1`. Hermes keeps receipts by request id and answered the second with `admission_conflict`. The folder-move ledger already used `<launch>-cd`.

**Mechanism.** Three shapes. In the first two, a feature's output reached the screen through a path its tests never took: the tests called the renderer or the option directly, not the renderer the screen uses. In the next three, a feature kept a copy of state that another feature changes: a recall flag, a reported draft, a mode value. In the last, two ledgers drew request ids from one namespace and fences from separate copies; each ledger's tests used only its own ids. Each feature's tests drove it through its own entry point, where the copy is always fresh; the copy is stale only when the other feature's path runs first.

**Generalizable rule.** Test a feature through the path the screen or the loop actually takes; when a feature keeps a copy of state, refresh it on every path that changes the source; give every issuer of ids a server keeps its own prefix; and test the two features in the order a user meets them.

### A closed test listener keeps accepting while another thread spawns a process

**Evidence.** `crates/hermes-client/tests/support/mod.rs` (`bind_stale`) binds a socket and drops the listener at once. In the phase 2b acceptance run (#238) both `cargo test --workspace` runs failed `crates/hermes-client/tests/connect.rs` at a stale-socket assertion (line 825, then line 973, one each), while 18 runs of that file alone passed. A standalone probe on the same Mac (Rust 1.98.1, `std::process::Command` running `/usr/bin/true` from 8 threads) connected to a just-dropped listener 5,551 and 5,394 times in 20,000 tries, and 0 times with no spawning thread. With the wait loop now in `bind_stale` it connected 0 times in 40,000.

**Mechanism.** A child process starts with a copy of the parent's descriptors and closes the close-on-exec ones only when it executes its program. Until then the listening socket has a second holder, so it keeps accepting after the test drops its own copy. Discovery's connect then succeeds, the read fails, and the error is not "no gateway".

**Generalizable rule.** A socket a test closed is stale only once a connect is refused; wait for the refusal before asserting that nothing listens.

### A live test working in the temporary root captures every later temporary folder's checkpoints

**Evidence.** Hermes v0.22.4 `tools/checkpoint_manager.py` lines 1388 to 1412 (`get_working_dir_for_path`). `crates/talaria-cli/tests/live_automation.rs` and `live_pager.rs` used `std::env::temp_dir()` itself as the session folder. On 2026-10-25 the `fixture` profile's checkpoint store in the live test home held `$TMPDIR` as a registered project (created 10:37 EDT); the acceptance lead attributed a failed `live_rewind` run to it.

**Mechanism.** Before any project-marker walk, Hermes gives a path to the deepest registered checkpoint root that contains it. Once the temporary root is registered, a later test's own folder below it resolves to that root, so its checkpoints and agent-write ledger land on the shared root. Both tests now work in their own `tempfile::tempdir()`, but the registration already in the store stays until it is removed or the tests run under another `TMPDIR`.

**Generalizable rule.** Give every live session a fresh folder of its own, never a shared parent: Hermes treats a folder it has worked in as the owner of everything below it.

### A turn's fences arrive on the session's own `session.info`

**Evidence.** Hermes v0.22.4 `gateway/session_authority.py` lines 340 to 356 (`_publish_pending`),
`hermes_state_runtime.py` line 256; `crates/talaria-app/src/app.rs` (the link-event fence
observation); `crates/talaria-app/tests/mutate_wire.rs`
(`a_turns_new_fences_reach_the_next_mutation`). The live check
`live_picker_branch_and_switch_back` in `crates/talaria-cli/tests/live_session_picker.rs` was
refused with `revision_conflict` before the observation, and passed after it.

**Mechanism.** A turn raises the session's `runtime_revision` and `runtime_generation` without
any mutation receipt, and the gateway reports the new pair on the session's own `session.info`.
The foreground mutation ledger presents those fences to the next `session.mutate`, so it has to
observe that event. Without the observation the ledger keeps the revision the session opened
with, and the next branch or rename is refused as a fence conflict. The `cd_ledger` observed
the same event for the `/cd` move, which is why the omission was invisible.

**Generalizable rule.** A fix that reads a value from a later event needs a test that feeds that
event; removing the read must turn the test red. The `/cd` move's use of the same value was not
coverage of the branch path, and no test failed when the branch path lost it.

### Duplicate session titles answer -32603

**Evidence.** Hermes v0.22.4 `gateway/session_controls.py` lines 319 to 330, `tui_gateway/ws.py` lines 431 to 441 and `hermes_state_runtime.py` line 23; `crates/talaria-app/src/directory.rs` (`DirectoryService::rename_result`); `crates/talaria-app/tests/mutate_wire.rs` (`taken_title_is_a_gateway_error`). The live check `live_rename_round_trip` in `crates/talaria-cli/tests/live_session_picker.rs` was not run for this change, so the fact rests on the source.

**Mechanism.** A rename to a title another session holds raises a plain `ValueError` in Hermes's title store. The dispatcher catches only `RuntimeStoreError` and `sqlite3.Error`, so the error reaches the WebSocket loop, which answers `{"code": -32603, "message": "internal error"}` with no `data.reason`. Talaria refuses empty and over-long titles itself before sending, which leaves a duplicate title as the likely cause of a -32603 on a rename.

**Generalizable rule.** When a gateway error carries no reason, map it by elimination: let the client's own checks rule out the other causes, then name the one left.

### Stored scope through a sibling connection

**Evidence.** Hermes v0.22.4 `gateway/session_controls.py` lines 130 to 131 and 154 to 164, `gateway/session_local_migration.py` lines 19 to 27, `gateway/run_api.py` lines 371 to 375, `gateway/session_listing.py` lines 88 to 106; `crates/talaria-app/src/directory.rs` (`start_list`). The live check `live_stored_scope_report` was not run for this change.

**Mechanism.** A host-scoped connection that names another served profile reaches it through a sibling `AuthorityConnection`. The sibling copies the connection's identity with the other profile's id and registers as a native legacy transport, so `session.list` with `scope: "stored"` returns that profile's closed sessions rather than an empty list. A session counts as stored only when its last viewer detached with an `end_reason`; Talaria's detach sends none, so a session Talaria left stays in the live scope, and the picker asks for both.

**Generalizable rule.** Before reading an empty list from a routed call as "nothing there", confirm the route can see that data at all.

### A rewind's result survives the mutation sender only through the contract override

**Evidence.** `crates/talaria-app/src/rewind.rs` (`failure_from_mutation`) reads `rewound_count` and `target_message` from `MutationOutcome::Committed`; `crates/hermes-contract/src/generated/schemas.rs` (`SessionMutateResult`, the `extra` map added by the model picker's override, issue #230).

**Mechanism.** `MutationClient::send` decodes the reply into the generated `SessionMutateResult` and encodes it again. That type names only `session_id`, `operation` and `revision`; every field of the operation's own projection survives only through the flattened `extra` map. Without it a rewind would look committed but carry no count, no new generation and no target text, and nothing would fail.

**Generalizable rule.** When a typed client decodes and re-encodes a result, check that the generated type keeps every field you read; otherwise a successful call quietly loses data.

### A reducer that returns effects is tested by running its effects

**Evidence.** `crates/talaria-app/tests/rewind_service.rs` (`drive`, and tests `session_updated_is_observed_and_still_reduced`, `dropped_connection_is_unknown_and_never_resent`, `rewound_prompt_loads_only_into_empty_composer`); `crates/talaria-app/src/app.rs` (`update`).

**Mechanism.** `app::update` performs no input or output; it returns `AppEffect::Rewind { ticket, call }` and waits for `AppMessage::Rewind` with the reply. The first versions of three tests called `update` once and then counted requests on the mock, which can never see one. The tests now run each call through `RewindService` against the mock and feed the reply back until none is left.

**Generalizable rule.** To test an effect-returning reducer end to end, drive its effects in a loop; never expect side effects from the reducer call itself.

### `session.updated` still has to reach the session reducer

**Evidence.** `crates/talaria-app/src/app.rs` (`link_event`); `crates/talaria-core/src/session/reducer.rs` (`session.updated` is a known silent type); `crates/talaria-app/tests/rewind_service.rs::session_updated_is_observed_and_still_reduced`.

**Mechanism.** The model picker's change (issue #230) stopped passing `session.updated` frames to the reducer. The reducer does nothing visible with them, but it moves its replay cursor on every frame, so skipping one left the cursor behind the gateway's sequence. The frame now goes to the reducer and, when its operation is `rewind`, also to the rewind state.

**Generalizable rule.** A frame routed somewhere special still goes through the reducer that tracks sequence numbers.
### Failed submissions must retain their own attachment namespace

**Evidence.** Issue #224's application regressions submit an image, begin a new draft
with a separately staged image using the same visible label, then deliver a late refusal
or unknown outcome for the first submission.

**Mechanism.** Restoring the first payload directly would overwrite both the newer
text and its image label. Failed payloads stay owned by their submission until the current
draft is sent or cleared. Only then does the loop restore the earlier display and media.
Raw-key burst collection is also temporary editor state, not a deliberate draft clear.

**Generalizable rule.** Recover an older operation only into an available destination;
derive insertion ranges after buffered input has been committed.

### Editor acknowledgments belong to the transition that made the edit

**Evidence.** Issue #224's live mention check and application draft-ordering regressions.

**Mechanism.** Queuing an unversioned sanitized draft behind another keyboard input
can replace the newer draft with an older snapshot. Likewise, an attachment arriving
during a raw-key burst must flush those keys before deriving its insertion range.
The loop applies the editor's acknowledgment through the pure update before handling
another external message. Completion edits replace only their query, retaining the
caret before trailing text. Timer-flushed raw keys remain typed edits for completion;
bracketed pastes keep their separate routing.

**Generalizable rule.** Reconcile an edit with the authoritative buffer at the same
event boundary; derive later ranges from the reconciled state.

## 2026-10-25 — Input integrations must preserve context and draft ownership

**Evidence.** Combining completion keys with terminal comforts compiled, but a
different order in the action enum and its lookup table shifted seven bindings.
A completion binding could also shadow suspension outside the completion list.
Programmatic editor and history loads needed to update the application's draft,
just as ordinary typing did.

**Mechanism.** Binding vectors use action discriminants as indexes, so enum and
table order must agree. Composer and completion resolution now use their own
contexts. Local draft replacements report their new text before a palette-close
action; this closes the current draft without reopening an older completion.

**Generalizable rule.** Preserve indexing and context boundaries when combining
input features, and send programmatic draft changes through the same state path
as typing.

## 2026-10-24 — An alternate-screen reset can restore a stale cursor

**Evidence.** Returning from vi preserved the edited draft but erased forty visible
history rows. An emulator regression reproduced the loss after a child had already
returned to the primary screen; the same forced exit was safe in another emulator.

**Mechanism.** Resetting the scroll region homes the cursor, so the child must be
positioned after history again once that reset completes. Disabling the alternate
screen can also restore a stale primary cursor even when the primary screen is
already active. Saving the active screen's current cursor before the forced exit
preserves primary position without changing the saved primary cursor when the
child is still in the alternate screen. The subsequent probe can then safely
place the viewport without clearing earlier history.

**Generalizable rule.** Treat mode resets that restore saved state as potentially
non-idempotent; preserve the active screen's position before forcing a handoff.

## 2026-10-24 — Suspended time must not consume a resume deadline

**Evidence.** The live client resumed a counting reply after more than ten seconds
stopped, preserved all sixty numbers, but incorrectly reported an ignored stop.

**Mechanism.** A timeout started before the stop includes the entire suspended
interval. A worker can resume before another thread handles the continue signal,
so checking the flag before an already-expired deadline is insufficient. Starting
the bounded wait after the stop call returns leaves time for signal delivery.

**Generalizable rule.** Start a resume deadline after the blocking stop returns;
time when the process cannot run is not evidence that a signal was ignored.

## 2026-10-24 — A terminal probe is output, but it is not a ready input surface

**Evidence.** The comforts pseudo-terminal checks sent draft bytes after seeing the
startup cursor query. Those bytes were consumed by the probe, before the key
reader started. Waiting for the rendered composer instead preserved the draft;
waiting for the editor result after interruption preserved subsequent typing.
The editor, search, suspend, resume and ignored-stop checks then all passed.

**Mechanism.** Terminal ownership passes through explicit pause, mode release,
child execution, raw-mode restoration, input discard, probe and reader resume.
The application continues reducing messages while the child runs, and queues
terminal output until ownership returns. Reporter failures enter the same input
channel immediately rather than waiting for another state change to drain them.

**Generalizable rule.** Synchronize tests on the surface that accepts input,
and make ownership handoffs explicit; bytes written during setup do not prove
the reader is ready.
### The context figure and the category counts come from different places

**Evidence.** `crates/talaria-core/src/context/breakdown.rs` and
`crates/talaria-tui/src/context_view.rs`; the recorded session
`fixtures/frames/context-compaction.jsonl`; Hermes v0.22.4
`gateway/session_usage.py` and the `session.context_breakdown` result, whose
`context_source` names where the figure came from.

**Mechanism.** One reply carries two different measurements. The window's
percentage and the used and maximum token counts are the provider's own
accounting, so they move with every call. The category counts — the system
prompt, the tool definitions, the rules, the skills, the memory and the
conversation — are the gateway's local estimates of what each part costs,
because only the gateway can see them. A reply that says
`context_source: provider_usage` therefore has a provider's percentage beside
locally estimated parts, and the two can disagree; the block says so on its
source line rather than presenting the whole reply as one measurement.

**Generalizable rule.** When one reply mixes a provider's accounting with the
gateway's own estimates, say which is which instead of printing one number.

### A compaction makes the context figure wrong, so it is hidden

**Evidence.** `crates/talaria-core/src/context/tracker.rs` and its tests; the
`session.updated` event that follows a committed compaction, and the
`status.update` kinds `compacting` and `compacted`.

**Mechanism.** A compaction replaces the earlier conversation with a summary,
so the token count that was true before it describes a conversation that no
longer exists. The number comes back only with the next usage reading. Until
then the figure is several times too high, which is worse than showing
nothing: a person who reads it decides the session is nearly full. The
tracker therefore hides the figure from the status line, the usage block and
the context block from the moment a compaction is known — its own, another
client's, or the gateway's automatic one — until a fresh reading arrives.

**Generalizable rule.** After an event that invalidates a cached measurement,
hide the measurement until it is measured again; do not show a stale one.

## 2026-10-25 — An open transcript must hear search keys and streamed cells

**Evidence.** `input_key` and the inbound arm of `link_event` in `crates/talaria-app/src/app.rs`; the key arm of `apply_transcript` in `crates/talaria-cli/src/run.rs`. Issue #222.

**Mechanism.** The close key and Escape were decided before the search prompt, so a letter typed into a search closed the transcript, and the first Escape after a confirmed search closed it instead of clearing the query. Escape is reserved on the transcript screen and is not a binding, so the screen maps a bare Escape to the pager's escape action itself. A streamed session event updates the cells the transcript is showing, so an open transcript is told that the cells changed.

**Generalizable rule.** Keys that belong to an open prompt are routed before the screen's close keys, and a view that is open is told when the data it shows changes.

## 2026-10-25 — A search keystroke must not rescan the match list per row

**Evidence.** `draw_body` in `crates/talaria-tui/src/pager/mod.rs`; `folded_search_text` and `find_all` in `crates/talaria-tui/src/pager/search.rs`; the `first search keystroke` row of `crates/talaria-tui/benches/pager.rs`, whose budget is 50 ms. Issue #222.

**Mechanism.** The body asked for the current cell's rendered hits, and counted that cell's matches with a linear filter, on every row of the viewport. The match list is ordered by cell, so the count is the width of one slice and two binary searches find it. The rendered hits are the same for every row of the cell, so they are computed once when the cell changes. An ASCII cell used to build three temporary vectors per cell and to allocate a lowered copy of each field; ASCII text is now folded in place and its matches are written straight into the result.

**Generalizable rule.** A cost that depends on the cell, not the row, belongs outside the row loop, and a count in a sorted list is a pair of binary searches.

## 2026-10-24

### The slash palette fixture keeps the file name as its scenario

**Evidence.** `fixtures/frames/slash-palette.jsonl` (header field `synthetic`); `crates/hermes-client/tests/fixtures_replay.rs` requires `scenario` to equal the file stem. Issue #223.

**Mechanism.** Replay rejects a header whose scenario is not the file stem. The stand-in file therefore uses scenario `slash-palette` and an extra `synthetic` field set to true. The replay parser ignores fields it does not read, and a scan for the word synthetic still finds it. The operator's recording drops that field when it replaces the file. Requests in the file are matched to replies in sequence order, because a later call can reuse an earlier JSON-RPC id.

**Generalizable rule.** When a fixture checker keys off the file name, put the file name in the required field and carry any extra status in a field the parser ignores.

### Slash completion keys are shared, and a missing slash method falls back once per command

**Evidence.** `crates/talaria-tui/src/keys.rs` (`completion_next`, `completion_prev`, `completion_accept`, `completion_close`); `crates/talaria-app/tests/commands_mock.rs` (`method_not_found_falls_back_to_command_dispatch_once`). Issue #223.

**Mechanism.** Mention completion and the slash palette use the same four key actions, so this unit adds them and the mention unit reuses them. `command.dispatch` is sent only after `slash.exec` returns JSON-RPC -32601, and only for that command. The next command tries `slash.exec` again. A refusal does not fall back.

**Generalizable rule.** A compatibility fallback is a property of one call, not of the connection.

### The slash palette draws in the live region

**Evidence.** `crates/talaria-tui/src/palette/render.rs`; `crates/talaria-tui/tests/palette_render.rs` (`closing_palette_leaves_nothing_in_scrollback`). Issue #223.

**Mechanism.** The palette is a live-region section under the composer. Closing it leaves the scrollback as it was, because nothing was inserted into the terminal history.

**Generalizable rule.** An overlay that must disappear completely belongs in the live region, not in committed history.

### A refusal hint marks a slash name as known, even when the catalogue omits it

**Evidence.** `crates/talaria-core/src/commands/outcome.rs` (`unsupported`); `crates/talaria-app/src/commands.rs` (`CommandRunner::describe`); `crates/talaria-app/tests/commands_replay.rs`, whose mock catalogue has no `/worktree` but expects the "not available" wording for it. Issue #223.

**Mechanism.** Hermes attaches `data.detail` to an `unsupported_command` refusal only from its hint table for registry commands; a name it does not know gets no hint. So a name counts as known when the held catalogue lists it or the refusal carries a hint. When no catalogue has arrived yet, the runner fetches one before wording an `unsupported_command` refusal; only when that fetch fails does the "no catalogue" wording apply.

**Generalizable rule.** When the wording of an answer depends on state that the answer itself proves, read the proof from the answer before falling back to cached state.

### The keymap's resolve is not context-aware

**Evidence.** `crates/talaria-tui/src/keys.rs` (`KeyMap::resolve`, `KeyMap::completion`); `crates/talaria-cli/src/run.rs` (`terminal_input`). Issue #223.

**Mechanism.** `KeyMap::resolve` returns the first action in `Action::ALL` order whose chord matches, so a composer action shadows a completion action bound to the same chord (Up, Down, Esc). While a completion list is open the screen asks `KeyMap::completion` first, which looks only at the completion context; otherwise the composer gets the key.

**Generalizable rule.** When one key means different things by context, look it up by context, never by a global order.

### Enter is decided by the palette after the composer has already taken the draft

**Evidence.** `crates/talaria-app/src/app.rs` (`palette_enter`, `follow`); `crates/talaria-cli/src/run.rs` (`report_draft`). Issue #223.

**Mechanism.** The composer clears its draft and records history on Enter before the loop sees the key. The loop therefore puts the draft back when the palette neither runs nor completes anything, loads `/name ` when Enter completed a command that takes an argument, and leaves the composer empty when a line runs. The screen does not report the draft after a submit: that empty draft would arrive after the loop's load and close the palette the loop had just reopened.

**Generalizable rule.** When two owners react to one key, one decides and tells the other; never let both report the result.
### Clipboard extraction and asynchronous fixtures need their actual completion signal

**Evidence.** Issue #224's clipboard runner and attachment-service tests. The pinned
Hermes AppleScript writes the PNG destination itself; its standard output carries a
status or `fail`. The service performs file checks and encoding on blocking workers.

**Mechanism.** Redirecting AppleScript output into its destination can damage the
image. A fake must model the script's file write. Likewise, yielding a fixed number
of times does not establish that a blocking worker finished, especially while Tokio's
clock is paused. Tests await a bounded readiness condition and retain explicit
virtual-time advances and negative deadline checks.

**Generalizable rule.** Observe the producer's real completion boundary, and keep
file output separate from command status output.

### Highlight ranges belong to a particular draft revision

**Evidence.** Composer range replacement and history recall tests in issue #224.

**Mechanism.** Byte ranges from the prior draft may point into unrelated text after
an edit or history recall. The composer invalidates stale highlights on revision
changes; the application supplies fresh ranges after reconciling its payloads.

**Generalizable rule.** Recompute ranges after text changes; restore payload identity
only through an explicit operation that owns that identity.

### The attachment fixture's scenario name is the file stem

**Evidence.** `fixtures/frames/attachments-mention-image.jsonl`. `crates/hermes-client/tests/fixtures_replay.rs` requires `header.scenario` to equal the file stem.

**Mechanism.** The unit specification names the recorder scenario `attachments` and issue 224 names the file `attachments-mention-image.jsonl`. The replay test fails when those differ. The header uses the file stem and `synthetic: true`. The recorder returns Failed immediately and does not drive this file as a model prompt.

**Generalizable rule.** The scenario name matches the jsonl stem.

### Shared completion keys are added on the branch that lacks them

**Evidence.** `crates/talaria-tui/src/keys.rs` on `p2-04-mentions-attachments`. `Action::ALL` is 25: the twenty composer actions, the four completion actions, and `attach_clipboard_image`.

**Mechanism.** The slash-palette branch adds the same four completion names and is not in this checkout. The first branch to merge adds them. This branch uses the same names in the completion context. Conflicts are checked per context, so Down stays move-down in the composer and next-row in the list.

**Generalizable rule.** One action name has one context. The count is the composer actions plus the actions this branch adds.

### The attachment update cannot take the terminal key type

**Evidence.** `crates/talaria-core/tests/layering.rs` forbids `talaria-app` from depending on `ratatui` or `crossterm`. `talaria_app::attachments::Action` lists the actions the update routes.

**Mechanism.** The specification types the key argument as the terminal crate's action. A normal dependency on that crate would fail the layering test. The screen maps its keys onto this crate's action enum. A dev-dependency on `ratatui` is only for the release timing test's `TestBackend`.

**Generalizable rule.** A domain update takes its own action enum.

### Hermes's inline diff is pre-rendered and localised

**Evidence.** `crates/talaria-core/src/diff.rs` (`parse_diff`); `crates/talaria-core/tests/diff_parse.rs` (`header_marker_is_locale_independent`, `multi_file_and_omitted_note`); Hermes v0.22.4 `agent/display.py` lines 752 to 827 and the `review_header` and `omitted_lines` strings in `locales/*.yaml`. Issue #221.

**Mechanism.** `tool.complete`'s `inline_diff` is not a unified diff. Hermes renders it for its own terminal:
- a localised header line that starts with two spaces and `┊`;
- one `<from> → <to>` line per file in place of the `---` and `+++` pair, with no separator between files;
- every row wrapped in colour escapes;
- after 6 files or 80 lines, a localised `… omitted N diff line(s)` line.

The reducer strips the escapes. The parser drops the header by its `┊` marker without reading its words, opens a file at every `→` line outside a hunk, and keeps the omitted line as a note. Hermes's renderer already loses a removed row whose text starts `-- `, so only a raw diff, whose hunk counts the parser trusts, can show that row.

**Generalizable rule.** When a server pre-renders text for its own screen, parse its structure by markers, never by its localised words.

### The gateway socket never sends a tool summary

**Evidence.** `crates/talaria-core/src/session/tool_view.rs` (the succeeded and failed outcome rules); `crates/talaria-core/tests/tool_view.rs` (`success_with_nonzero_exit_shows_exit_but_stays_succeeded`, `failed_headlines_from_terminal_shapes`); Hermes v0.22.4 `tui_gateway/tool_progress.py` lines 99 to 113, absent from `gateway/run_turn_progress.py` lines 58 to 70. Issue #221.

**Mechanism.** Only the in-process terminal gateway adds `summary` to `tool.complete`, and only for a few tools. Talaria connects to the gateway socket, so `summary` is always absent there. The header headline is therefore worded from what always arrives:
- `is_error`, which Hermes has already decided;
- the result's integer `exit_code`;
- the first non-blank line of `user_summary`, `error`, `exit_code_meaning`, `message` or `reason`.

A `summary` is used only when one happens to be present.

**Generalizable rule.** Build the screen on fields every transport sends; treat a field one transport adds as an optional extra, never as the source.
### The gateway sends the whole plan, and only to the turn that owns the screen

**Evidence.** `crates/talaria-core/src/checklist.rs` (the model and the tracker) and
`crates/talaria-tui/src/checklist.rs` (the panel and the block); the recorded session
`fixtures/frames/todo-checklist.jsonl`, whose eight `todo.updated` frames carry revisions 1 to 8
and never a partial list; Hermes v0.22.4 `gateway/run_turn_progress.py:870-873` (the gateway
publishes the snapshot right after the tool completes, and only for a turn with an approval
owner on a local source), `gateway/local_viewer_events.py:206-226` (the tool's own result carries
the list and the revision), `tools/todo_tool.py:287-290` (the tool's names) and
`ui-tui/src/content/hotkeys.ts:33` (the terminal interface binds Ctrl+T to its subagent overlay).

**Mechanism.** The agent keeps a short plan in its todo tool and sends the whole plan as one
event every time the tool runs, so a client replaces its copy and never merges. The tool is
deferred behind the tool-search bridge by default, and the bridge unwraps the name before the
event reaches the gateway, so the event still names the tool. The arguments a tool call carries
when it starts may hold only part of the list, so reading them would show a row that never
existed. Because the event is published only for the turn that owns the screen, a client that
does not own the turn never sees a plan at all.

**Generalizable rule.** Take a plan from the event that carries all of it, replace it whole, and
ignore the arguments a call announces on the way in.

### A scrollback commit scrolls the screen, so the top row leaves it

**Evidence.** `insert_rows` and `repaint_live_rows` in `crates/talaria-tui/src/terminal.rs`; the
commit in `crates/talaria-tui/tests/checklist_render.rs` writes two rows into a terminal whose
live region is two rows tall, and the emulator shows the row that was on the screen before the
commit one line further up.

**Mechanism.** A commit cannot write above the live region without scrolling, because the
terminal's own scrollback only fills when the screen scrolls. The live region is painted again
below the new rows, and each of its rows costs one newline at the last row, so the screen moves
up by the height of the live region and the rows above it leave the visible area. Nothing is
erased: the rows are in the terminal's scrollback, and the emulator that keeps that history is
the one that can show them.

**Generalizable rule.** After writing to a terminal's history, read the history, not the screen:
the screen scrolls by the height of whatever lives at the bottom of it.

### Hermes restore rewinds the newest turn and ignores the queue

**Evidence.** Issue 233. A whole-folder `rollback.restore` removes the newest user turn by Hermes's own rule, and its idle check does not see queued prompts (unit specification facts H17, H46 and H18).

**Mechanism.** The restore can remove a different row from the prompt the person chose, and a session with prompts queued but no running turn still accepts the restore and then refuses the conversation rewind. Talaria restores, reads the session again, and sends `session.mutate` operation `rewind` only when the chosen prompt is still active.

**Generalizable rule.** After a restore, trust a fresh read for what the conversation still contains. Do not assume the target you sent is the turn Hermes removed.

### An empty acceptance record is a filled record with no results, not a skeleton

**Evidence.** `docs/acceptance/v0.7.0/phase-1.md` and `docs/acceptance/v0.7.0/check-record.sh`
(`docs/handoff/2026-10-22-next-steps/units/PH1-ACC.md`, sections 4 and 6.1); the red run of the
committed record ends `ACCEPTANCE_RESULT: FAILED (70 problems, 0 of 70 rows PASS)`.

**Mechanism.** The checker refuses a header line that still holds a `<...>` placeholder, so a
skeleton with empty headers can never be checked: the red-phase record already carries the real
candidate, the pinned release, the platform and the date, and only the result column is empty.
That record is committed before the checker exists, because the stub cannot produce one problem
per row; it prints a single `FAILED (stub)`. The red run of the record is therefore taken from
the committed files with the finished checker, not from the commit that introduced them. The
`awk` row shape follows the same counting: splitting `| a | b | c | d | e |` on `|` gives seven
fields, because the leading and trailing pipes make two empty ones, and five cells are counted
that way.

**Generalizable rule.** A red-phase artefact that the checker will reject for placeholders must
already carry its real metadata; leave only the results empty, and take the red run from the
committed files once the checker exists.

## 2026-10-23

### One task per prompt lets held prompts overtake each other

**Evidence.** `Executor::new` in `crates/talaria-app/src/app.rs`; `prompts_held_until_ready_in_order_with_cap` in `crates/talaria-app/tests/session_flow.rs` saw prompt 3 reach the mock before prompt 1.

**Mechanism.** A call's frame is written when its future is first polled, not when it is built. Spawning one task per `prompt.submit` lets the scheduler poll them in any order, so ten held prompts released together reached the gateway shuffled. All prompts now go through one worker that sends them one at a time in submission order; Hermes queues a prompt sent to a busy session, so waiting for each receipt costs only the round trip.

**Generalizable rule.** When order on the wire matters, put the calls through one queue; spawning them separately keeps only the order of creation, not of sending.

### A killed git can still hold its output pipe open

**Evidence.** `find_git_toplevel` in `crates/talaria-app/src/connection.rs`; its test's sleeping stand-in is a shell script that runs `sleep 30`.

**Mechanism.** Killing the timed-out `git` process kills the shell, not the `sleep` it started, and that grandchild keeps the write end of standard output open. Reading the pipe after the kill would block until the grandchild exits, 30 seconds instead of 5. The lookup therefore reads standard output only after a normal exit and returns `None` straight after a kill.

**Generalizable rule.** After killing a child on a timeout, do not read its pipes; only a child that exited by itself has finished writing.

### The application loop reaches the terminal only through a trait

**Evidence.** `Screen`, `ComposerDeadline` and `StatusHost` in `crates/talaria-app/src/app.rs`; `TuiScreen` in `crates/talaria-cli/src/run.rs`; `domain_crates_never_reach_a_terminal_library` in `crates/talaria-core/tests/layering.rs`.

**Mechanism.** `talaria-app` may not depend on `talaria-tui`, which brings ratatui and crossterm. The composer, the key map, the prompt cards and the status command therefore live behind a trait the binary implements. The loop hands the screen a borrowed view and gets back plain actions (submit, interrupt, quit, an answer). One consequence is that `talaria-app` cannot build the key map, so key-map notices are produced by the binary and passed into the loop.

**Generalizable rule.** When a layering rule keeps a crate away from the UI library, the loop owns the state and the UI is a port that turns raw input into intents.

### A detach that names an end reason stops background work

**Evidence.** The detach parameter builder and `crates/talaria-app/tests/wire_params.rs` (`resume_detach_submit_params_exact_keys`).

**Mechanism.** The gateway treats `end_reason` on detach as an instruction to interrupt the session's background work and close its row. The detach body therefore carries the session id and the subscription id only. The key is absent, not null.

**Generalizable rule.** When a field's presence changes a lifecycle, build the object by the keys it must have and test that set, rather than serialising a generated struct that fills the field in.

### Continue must not take the newest session of any folder

**Evidence.** `belongs` and `workspace_key` in `crates/talaria-app/src/launch.rs`, and the continue tests in `crates/talaria-app/tests/session_flow.rs`.

**Mechanism.** The gateway's own lookup falls back to the newest session of any folder, and a session's folder is fixed when it is created. Following that fallback would open another project's session. Continue fails closed when the folder is missing or lies outside this workspace.

**Generalizable rule.** A "most recent in this place" lookup must not widen to every place when the local lookup misses.

## 2026-10-23 — Shift+Enter reaches the composer only with the Kitty keyboard protocol, and fast typing without bracketed paste is indistinguishable from a paste

**Evidence.** crossterm 0.29.0 `src/event/sys/unix/parse.rs`: a legacy carriage return is Enter
whatever was held, and only the protocol's `CSI 13 ; 2 u` becomes Enter with Shift; byte 0x0A
arrives as Ctrl+J. `crates/talaria-tui/src/composer/paste_burst.rs`; the tests
`composer_paste.rs` and `composer_pty.rs`.

**Mechanism.** Shift+Enter is a hypothesis per terminal until the operator's terminal matrix
settles it: a terminal without the protocol sends a plain Enter, which submits. Ctrl+J and
Alt+Enter (`ESC` then `CR`) arrive as distinct keys everywhere, so they are defaults, and the empty
composer's placeholder names Alt+Enter when the start-up probe found no protocol. Without
bracketed paste, a paste is plain characters a few milliseconds apart. The burst detector starts at
the third character within 8 ms of the one before, so a pasted first line of two characters or
fewer submits at its line break (`hi`, a break, `there` sends `hi`). Bracketed paste is the main
path and has no such limit. A paste delivered before the program has switched raw mode on is
echoed by the terminal and then read by the start-up probe, so a test must wait for the first
frame before it writes.

**Generalizable rule:** a key the terminal cannot encode needs a second default that every
terminal can send, and a timing heuristic needs its known false case written down.

## 2026-10-23 — A document test must assert the file before it calls a stub

**Evidence.** `crates/talaria-app/tests/config_doc.rs` `doc_default_shape_loads_cleanly` and
`crates/talaria-tui/tests/keymap_doc.rs` `doc_keys_equal_defaults` count fenced toml blocks in
`docs/configuration.md` before calling the loader. The file on this branch has two such blocks.

**Mechanism.** The loader is a stub in the red commit. Calling it first makes the failure the
stub, and a later parser can go green while the document still carries the old tables. The count
runs first, so the red failure is the document.

**Generalizable rule:** when a red test is meant to fail because existing data is wrong, assert
that data before calling any unimplemented function.

## 2026-10-23 — A status line is fed by declared fields, not by reported ones

**Evidence.** The status line reads the session's model, effort, working folder and branch from
the `info` object of the gateway's settings snapshot. At the pinned Hermes revision (v0.22.4,
commit `4d04303818b6`) the usage view declares `cost_usd` and `cost_status`, but no live path in
`tui_gateway/`, `gateway/` or `agent/context_breakdown.py` sets either one, and Hermes's own
terminal bar draws no cost. The `session.info` notification is a separate hazard: it can be a
partial payload that holds only the stored session id, the pending flag, the authority epoch and
the running flag, and no notification ever carries the branch — only the `session.info` method
result does.

**Mechanism.** A field that a schema declares is not a field the client will ever see. The cost
segment of the status line therefore stays hidden until a value arrives, and a caller that
replaces its settings wholesale on a `session.info` notification loses the model, the effort and
the branch whenever the payload is partial. A missing figure and a reported zero are different
facts, and the row must not invent one from the other.

**Generalizable rule.** Treat a declared wire field as absent until a live producer sets it, and
merge session settings field by field instead of replacing them; a segment that has no figure
stays hidden rather than showing zero.

## 2026-10-23 — A child process group is only as safe as its cleanup traps

**Evidence.** The Python status runner leaked a helper on every tick until four traps were added,
and the Rust runner needed the same four. The group kill must not depend on the leader still
being alive: a command such as `worker & echo ok` reaps its leader at once and the worker keeps
the output pipes open, so the run waits out its whole timeout unless the group is killed when the
leader exits. The child's process id has to be recorded before the first `await`, or a shutdown
that lands while the child is still starting leaves it running. The output caps have to be applied
while reading, because reading to the end first turns one flooding command into resident memory.
And the recorded process id must be cleared when the run ends, or a shutdown hours later signals
a process group id the kernel has handed to something else. The process group is killed on every
path — success, failure, timeout, cancellation — and `ESRCH` and `EPERM` are both ignored.

**Mechanism.** A process group outlives the leader that named it, so the lifetime of the group and
the lifetime of the leader are different things. Cleanup that hangs off the leader's exit status
misses the helpers; cleanup that hangs off a stored id outlives the run it belonged to.

**Generalizable rule.** Record a child before it can outlive the call that started it, kill the
whole group on every exit path, clear the record when the run ends, and never treat an ignored
signal as a failure.

## 2026-10-23 — Inline scrollback: `vt100` hides lost rows, and tmux tells the program about a resize late

**Evidence.** `crates/talaria-tui/src/terminal.rs` (`insert_rows`, `resize`); the scrollback tests
in `crates/talaria-tui/tests/scrollback.rs`; `tests/tmux_scrollback.rs` run against tmux 3.7c.

**Mechanism.** `vt100` 0.16.2 sends a scrolled-off row to its scrollback only when no scroll
region is set, and history is written by scrolling inside the region over the rows above the
viewport. So a `vt100` scrollback test passes while lines are lost. The tests assert scrollback
with `alacritty_terminal` 0.26.0, which keeps history whenever the scrolled region starts at the
top line. Reverse index scrolls a region down only when the cursor sits on the region's top
line: a slide whose region starts one row below the viewport only moves the cursor up. That
slide does nothing, and a repaint after each commit hides it. A one-row region is invalid in
both emulators, so the live region is capped at the row count minus two.

The start-up probe reads replies straight from the descriptor until the device-attributes
reply arrives or 200 ms pass, then drains input until it has been quiet for 50 ms. A reply
later than that (a slow link) still reaches the key reader as keystrokes.

The resize model, no cursor query, is exact in `alacritty_terminal` and in tmux when the program
hears of each resize before it writes again. tmux resizes the pane's grid at once but sets the
pty size and sends the window-change signal later. At most one notice goes out per 250 ms, so a
second resize 150 ms after the first is reported about 250 ms after it (measured: commits every
20 ms kept the old geometry for nine commits). Every absolute row the renderer writes in that
window lands on the wrong row: the scroll region over the history, the cursor moves of a commit
and the live-region diff. With commits every 20 ms through two resizes, lines land inside older
history and a live-row diff overwrites a history row. Without the resizes the same run is exact.
Known limits that remain: with less scrollback than a grow assumes, stale live rows stay above
the viewport; a shrink below the live region pushes live rows into scrollback before Talaria
hears of it; a width change can reflow long committed rows; quick resizes can reach Talaria as
one event.

**Generalizable rule.** A test of scrollback must use an emulator that keeps history under a
scroll region, and a renderer that addresses rows absolutely must assume the terminal's geometry
can change before the program is told.

## 2026-10-24 — A live count is provider chunks, and the replay ring holds 512 events

**Evidence.** Against Hermes v0.22.4, a solo run of
`dropped_link_mid_turn_replays_exactly_once` finished the count-to-300 turn
after 10 `message.delta` frames (8.77s) and then completed. Ten fill turns
raised the session sequence by 180, short of the 600 rise the long-outage test
asks for. That gateway keeps a per-session replay ring of 512 events. The live
test therefore drops after 4 deltas (`DROP_AFTER_DELTAS` at
`crates/hermes-client/tests/live_reconnect.rs:43`) and stops the fill at 40
turns (`FILL_TURN_CAP` at `crates/hermes-client/tests/live_reconnect.rs:46`).
The serial run then replayed 4 events with `duplicates=0 missing=0`, and the
long outage printed one `GAP reason=snapshot_required` and `RESYNCED at seq 608`.
The issue text still says drop after 40 deltas and at most 10 fill turns. Those
two numbers are not reachable on this model.

**Mechanism.** The gateway publishes one `message.delta` per provider chunk,
not per token, so a 300-number answer is about ten frames. The ring evicts by
count. Ten turns cannot cross 512 frames when a turn stamps about 18 events.
Forty turns can. The exactly-once, single-gap, and resync assertions are unchanged.

**Generalizable rule.** Size a live drop and a live eviction against measured
frames per turn and the gateway ring. Do not treat a token count as a frame count.

## 2026-10-23 — A new socket gets no live events until session.resume

**Evidence.** At Hermes v0.22.4 a session subscription lives on the connection that
created it. `session.events.since` reads the ring and does not subscribe. Issue 200's
link calls `session.resume` from `begin_replay` in `crates/hermes-client/src/liveness.rs`
before `session.events.since`. The same live runs showed a second wire mismatch:
`CanonicalCreateParams.max_turns` has no skip-if-empty rule, and its generated default
`MaxTurns::Null` is sent as JSON null. Hermes rejects that with `invalid_params` and
detail `unreadable cap: None`. Hermes accepts the integer variant.
`MaxTurns::from(30)` is `MaxTurns::Integer(30)`. The live reconnect test and the
reconnect watch send that integer instead of `MaxTurns::Null`.

**Mechanism.** A subscription belongs to its connection, so a new socket stays outside
the session fan-out until `session.resume` attaches it. The null cap is a separate
mistake: a schema default that serializes is still on the wire, and Hermes reads
`max_turns` only as an integer.

**Generalizable rule.** A replay buffer is not a subscription; call `session.resume`
before replaying. Do not send JSON null where the gateway requires an integer.
## 2026-10-23 — Performance windows use arrival clocks, including queued output

A child can finish its report while output already received by the pseudo-terminal
reader is still waiting for the measurement thread. Closing a window when the report
is noticed loses those final frames. Frame-byte and frame-count windows therefore
use reader arrival timestamps and drain queued chunks through the cutoff. Key latency
uses the same timestamps, while write lag is reported separately.

CPU mean uses total process CPU time over the elapsed measurement interval; averaging
percentages is wrong when process sampling takes uneven time. Missing process samples
are measurement failures, never zero CPU or memory. The version query is also a child:
it needs the same kill-and-wait guard, a deadline, and bounded captured output.

Rule: use arrival timestamps for output windows and fail explicitly when a required
measurement is unavailable.

## 2026-10-23 — Reconnect recovery needs original parameters and incident boundaries

Replay events must keep their original JSON parameter objects alongside the generated
result decoder. Serializing a generated replay event back into JSON loses unknown envelope
fields and can change optional nulls. The client validates the typed result and decodes each
original event through the same event decoder as live traffic before delivering any window.

A replay gap ends an incident only when the consumer installs a fresh snapshot cursor.
Two incidents can have the same delivered-event offset when no events arrive between
resyncs. The property oracle therefore records deliveries, gaps, and resyncs in chronological
order; it still checks exactly-once delivery, contiguous runs, and one gap per incident.
The test setup also uses a contiguous post-snapshot cursor and the existing active replay
token rather than accidentally starting that replay twice.

The channel records closure time independently of consuming its inbound queue. A full
link event buffer can delay that consumption; measuring stability at consumption would
reset backoff for a socket that actually closed before the five-second stable interval.
Gateway re-attachment uses the canonical typed methods and omits generated optional
defaults so resume sends only its session id and replay sends exactly its three cursor keys.

Closing a channel can resolve an in-flight replay as `Unknown` before the link consumes
its queued closure. Before applying a replay reply, the link checks the channel's generation
and recorded closure. A lost replay keeps its cursor for the next connection rather than
creating a snapshot incident. Hold-overflow evidence also survives repeated snapshots whose
cursors are still too old; it clears when a snapshot covers the lost prefix.
## 2026-10-23 — The gateway ends the parent turn before a delegated child completes

**Evidence.** Recording the `subagent-batch` fixture against Hermes v0.22.4 failed all three attempts
with "no subagent.start and subagent.complete". A debug listing of the event types showed
`subagent.start` arriving, then the parent's `message.complete`, and no `subagent.complete`. The
gateway log showed `delegate_task` finishing in 0.04 s and the child sessions running for several
seconds after the parent turn had ended. `tools/record-fixture/src/lib.rs` (`drive`) now keeps
listening for up to 60 s after the last turn when the scenario is `subagent-batch`.

**Mechanism.** Delegation is asynchronous: the tool call returns as soon as the children are
spawned, so the turn's own completion does not bound the children's lifecycle events.

**Generalizable rule:** a recorder that ends an attempt at the turn's completion must wait for the
events that only a background child can emit, or the fixture holds a start with no end.

## 2026-10-23 — A start-anchored key-name pattern let prefixed provider keys through

**Evidence.** The Python recorder's key-name net (`talaria/recorder/redact.py` at the tag
`python-final`) anchored its API-key pattern at the start of the name, so `openai_api_key`,
`OPENAI_API_KEY`, `anthropicApiKey`, `provider_api_key` and `X-Api-Key` all passed it. The Rust net
in `crates/hermes-client/src/redact.rs` (`is_suspicious_key`) adds an optional `(.*[-_])?` prefix
on the camel-normalized name and matches the squashed name as a suffix; `redaction_names.rs`
`prefixed_api_keys_and_ticket_withheld` holds the cases.

**Mechanism.** Provider credentials are almost always named `<provider>_api_key`, and a squashed
spelling (`openaiapikey`) has no separator left for a prefix group to stop at. A pattern written
for `api_key` alone therefore misses the names that matter most, and a scan built on the same net
inherits the miss.

**Generalizable rule:** a credential name pattern matches a suffix, never only a whole name or a
prefix, and is tested on squashed and camel spellings.

## 2026-10-23 — Paused tokio time races real socket round trips

**Evidence.** `tools/record-fixture/tests/scenarios.rs` `attempt_timeout_fails_attempt` calls
`tokio::time::pause()` and then drives a real `Client` over a loopback mock gateway. It failed 14
times in 30 runs of the suite, either before `session.create` returned or before the cleanup's
`session.detach` was read by the mock. tokio 1.54.1 `src/runtime/time/mod.rs:263-275`: when time is
paused and a timer is pending, every park polls I/O once with a zero timeout and then advances the
clock to the next timer unless the driver was unparked from outside.

**Mechanism.** A task woken by I/O during that park does not count as an unpark, so the clock jumps
to the earliest deadline (the attempt timeout, or a call's own 120 s timeout) while a reply is
still in flight. Every call in the P1-02 client owns a timer, so no implementation that keeps call
timeouts can make such a test deterministic.

**Generalizable rule:** pause tokio time only where nothing waits on real I/O, or advance it by hand
with `tokio::time::advance` after the I/O you need has completed.
## 2026-10-23 — A scalar `message.complete` text decodes

**Evidence.** `tools/contract-gen/contract_gen.py` `preprocess_schemas` drops the `anyOf` on
`MessageCompletePayload.text` when that union contains an empty schema. The generated field is
`Option<serde_json::Value>` at `crates/hermes-contract/src/generated/schemas.rs` line 10103.
`crates/talaria-core/tests/session_rules.rs` `unknown_status_string_ends_failed_with_one_notice`
asserts that `EventFrame::from_params` accepts `payload.text` set to the JSON string `"Hello"`.

**Mechanism.** Typify 0.8.0 turned the original string-or-anything union into flattened fields and
rejected a scalar string. P0-03 (issue 196), merged as `ace72b5`, normalizes that one site to an
unrestricted JSON value. `EventFrame::from_params` then decodes a string `message.complete.text`.
The reducer still reads payload fields from the raw params object. The generated frame does not
carry `is_error`, `context`, or a missing-versus-zero usage counter.

**Generalizable rule.** Decode success does not make the generated payload the source of every wire
field. Read the envelope from the frame and the payload from the raw params.

## 2026-10-23 — A snapshot's `pending` list is not its open prompts

**Evidence.** `CanonicalSnapshot` in `crates/hermes-contract/src/generated/schemas.rs` (the
`pending` field at line 2691 and the `prompts` field at line 2694). P1-05 section 11 and parent
issue 192. The check is `snapshot_open_prompts_come_from_prompts_not_pending` in
`crates/talaria-core/tests/session_snapshot.rs`, using
`tests/data/snapshot_pending_vs_prompts.jsonl`.

**Mechanism.** On Hermes v0.22.4, `pending` is the queued and started admissions. `prompts` is the
open approval and clarification questions. Restoring a card from `pending` would show a queued
sentence as a question. The reducer counts `pending` for the line `queued admissions ignored` and
builds prompt cells only from `prompts`.

**Generalizable rule.** Open questions come from `prompts`. `pending` is a count, not a transcript.

## 2026-10-23 — Typify needs explicit discriminator enums and distinct inline enum titles

**Evidence.** At Hermes v0.22.4, commit `4d04303818b61bf3aa09278af48356315515965b`,
cargo-typify 0.8.0 generated a plain string for a discriminator `const`. A decoded
`connectors.policy.get` allow policy selected `Effective::Unrestricted` and lost
its `connectors` and `tools`. Repeated inline enum titles also collapsed distinct
`Status`, `Scope`, and `Kind` value sets. The amended union tests exercise these
through the public method-result and event entry points.

**Mechanism.** Removing closed-object markers permits extra fields, exposing the
first-match behaviour of untagged unions. A shared enum title can additionally
reuse a type with the wrong values. The architecture review approved section 4.1
with amendments: convert only the 13 discriminator string constants to singleton
enums and drop their titles; retain the existing WaitBarrierTarget enum and all
15 unrelated constants. Six specifically listed inline string enum titles across
Status, Scope, and Kind are removed, including CanonicalPendingPrompt.kind so
the new Kind enum in Hermes v0.22.5 does not collapse with the pending-prompt kind.
Validation rejects ambiguous discriminator definitions and any remaining title
shared by different inline string-enum value sets.

The ProviderUsageWindow bisect accepts the schema alone but fails in the full
lifted document. Removing only `scope.default` clears it; removing only
`resets_at.default` does not. This remains a named default exception alongside
DisplayLease.viewer_id and MessageCompletePayload.text.

The recording also exposed a scalar-union bug: MessageCompletePayload.text is
`anyOf` a string and an empty schema. Typify emitted flattened fields and rejected
the recorded string as "expected struct Text". At that site only, preprocessing
removes the tautological union, preserving its meaning of any JSON value. The
unchanged recording example then decodes both completed messages successfully.

**Rule.** Verify discriminator selection and every inline enum value through
the consumer's real decode entry point; compilation alone cannot detect a lost
union variant or an enum title collapse.

## 2026-10-23 — Patterns guide trial with a fresh Haiku-tier agent

**Evidence.** Issue #197 (`P0-04`), the guide `docs/agents/patterns.md` at commit `1e64b8c`. A new
Claude Code session in a disposable worktree of that commit received the fixed prompt of the unit
specification ([units/P0-04.md](../handoff/2026-10-22-next-steps/units/P0-04.md), section 8) and
nothing else. The trial's code was not kept.

**Trial 1.**

Result: PASS

- Model and effort: Haiku 5.5 (`claude-haiku-5-5`) at effort `xhigh`, run non-interactively.
- Instruction files loaded by the tool itself: the repository's `AGENTS.md` and `CLAUDE.md`, the
  operator's global Claude Code instructions, and the instructions of the configured tool servers
  (the agent also called the Serena server's built-in instructions tool, which reads no repository
  file).
- Files opened by its own tool calls: `docs/agents/patterns.md`, `crates/talaria-tui/Cargo.toml`,
  `crates/talaria-tui/src/lib.rs` and `crates/talaria-tui/src/view.rs`; it created
  `crates/talaria-tui/src/keys.rs` and `crates/talaria-tui/src/view.rs`.
- Minutes: 3 (22 turns).
- Compile errors and fixes: one, `unresolved import talaria_core::Effect`: the guide says the real
  `Effect` lives in `talaria-core`, which has no such type yet; it defined an empty local `Effect`
  enum instead. Its two tests failed first by design, then passed; `cargo fmt` fixed two layout
  differences.
- Questions written: none (`TRIAL-QUESTIONS.txt` absent).
- Checks run by the lead afterwards: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test -p talaria-tui` (2 passed) and `cargo test -p patterns-check` all exited 0;
  `git status --porcelain` listed only `crates/talaria-tui/src/lib.rs`, `keys.rs` and `view.rs`.
  The snapshot test compares literal rows at 40 columns, with the version row built by `format!`
  from `env!("CARGO_PKG_VERSION")`.
- Guide changes made in response: none.

**Mechanism.** The overlay pattern gave a complete, compiled shape (enum variant, `open` method,
key handling that swallows keys, a render function into an area and a buffer, a literal-row
snapshot), so the agent copied structure instead of exploring. Its only error came from a name the
guide attributes to a crate that later units will fill.

**Generalizable rule.** A guide that names a real type its readers cannot yet import should say so
next to the name; a compiled stand-in example is what lets a small model finish without questions.

## 2026-10-22 — The Hermes gateway contract misled every bake-off builder in the same places

**Evidence.** [`docs/handoff/2026-10-22-next-steps/research/u16-stack-bakeoff.md`](../handoff/2026-10-22-next-steps/research/u16-stack-bakeoff.md)
§3 and §5: four agents (Sonnet 5.5 high and Haiku 5.5 xhigh, in Rust and in TypeScript) each built a
working gateway client against Hermes `22063fc09`; their clients are kept in
[`reference-slices/`](../handoff/2026-10-22-next-steps/reference-slices/README.md). Hermes source:
`gateway/session_controls.py` (submission keys), `gateway/session_finite.py` and `tools/approval.py`
(`_yolo_active`).

**Mechanism.** The generated contract is accurate about shapes but not about behaviour.
`prompt.submit` is refused unless it carries `submission_id` or `input_id`, which the schema marks
optional. Approval choices arrive in the order `once, deny, session, always`. `inline_diff` arrives
pre-coloured with ANSI escapes. `session.interrupt` leaves a pending approval open until its timeout.
And `unattended: true` on `prompt.submit` does not mean "no viewer": it auto-approves every dangerous
command in the turn. Separately, the Rust builders' extra fixes all sat in the inline terminal layer:
ratatui's inline viewport queries the cursor position, which crossterm cannot answer while its key
reader runs, and `insert_before` scrolls with a sequence that may not reach native scrollback.

**Generalizable rule.** A generated contract tells you what a message looks like, not what the
server requires or does with it; record live frames before trusting a schema's "optional", and read
the server's handler for any flag whose name sounds harmless.

## 2026-10-22 — Hermes changed shape under Talaria, and Talaria's approvals stopped working

**Evidence.** The 2026-10-22 next-steps research in
[`docs/handoff/2026-10-22-next-steps/research/`](../handoff/2026-10-22-next-steps/research/): u04
(client surfaces), u05 (release delta), u13 (hands-on drive against a live backend), and a live attach
probe recorded in `docs/handoff/2026-10-22-next-steps/03-hermes-today.md` §2. Hermes revision
`22063fc09`; Talaria `cafc640`.

**Mechanism.** Three Hermes changes landed after Talaria's design settled. (1) On 2026-09-14 Hermes
began declaring every gateway method and event as a typed model and generating an OpenRPC contract
from it. (2) On 2026-09-14 approvals, clarifications, sudo and secret prompts became server-to-client
JSON-RPC requests on the legacy socket, and from 2026-09-16 Hermes withdraws them from any client that
never sent `client.capabilities {server_requests: true}` — Talaria never sends it, so a live drive saw
a destructive command blocked with "the attached client cannot answer approval requests". (3) v0.22.0
(2026-10-13) made one supervised gateway per machine serve every profile, and v0.22.3 (2026-10-21) is
the first stable release in which that gateway owns every session and first-party clients attach to
it as viewers over the ticketed `hermes-gateway-v1` WebSocket. Talaria still dials a standalone
dashboard's legacy socket. Talaria's compatibility probe could not notice any of this,
because it was built on the premise that the gateway publishes no capabilities.

**Generalizable rule.** When the backend publishes a machine-readable contract, generate from it and
test against the running backend; a hand-pinned baseline of a fast-moving protocol fails silently at
exactly the paths a configuration-focused acceptance run does not exercise.

## 2026-09-11 — Turn completion status must drive session state and aggregation honesty

**Evidence.** `talaria/domain/state.py`, `tests/domain/test_moa.py`,
`tests/domain/test_turn_lifecycle.py`.

**Mechanism.** The Hermes gateway sends `message.complete` with `status`
('error', 'interrupted', 'complete'). Previously, Talaria's
`_on_message_complete` ignored `payload.status`, unconditionally marking
live Mixture of Agents (MoA) runs complete with fabricated aggregation
lines and treating raw error strings as assistant prose. Ordinary error
payloads synthesize error text in `payload.text`, which must not be
preserved as assistant output unless `payload.partial` is true; error
deduplication must be scoped per turn; and error lines must be clipped
to `TRANSCRIPT_LINE_CLIP`.

**Generalizable rule.** Never infer turn success from completion event
arrival alone; wire status must dictate terminal state, and synthesized
error text must never be relabeled as assistant output.

## 2026-09-07 — Four things in one release looked like verification and performed none

**Evidence.** All four surfaced during the v0.6.1 acceptance run.

1. A guard comparing a value to itself. `scripts/acceptance/v061_evidence.py`
   set `doc["candidate_commit"]` from `candidate_commit`, then passed
   `expected_commit=candidate_commit` to the validator. The comparison could
   not fail, and because the argument was non-`None` it also suppressed the
   sibling-receipt lookup that would have been the real check. Fixed in pull
   request #176.
2. A regex asserting about itself. A viewport test at
   `tests/transport/test_bridges.py:550` counted a pattern the prompt line
   could not match, so it passed only when the screenshot beat the scroll.
   Fixed in pull request #172.
3. A vocabulary mistaken for a scanner. `REFUSED_CLASSES` at
   `scripts/acceptance/v050_receipt.py:294` is a declaration vocabulary for what
   a redaction may claim it covered; it never drives a scan, every use being a
   membership test on a declared `covered_class`. Five of its six names happen
   to have an independent live check elsewhere — three in the structural rules
   of `PRIVACY_PATTERNS` at `:89`, one in the allowed-host allowlist, one in the
   capture-metadata closed vocabulary. One does not: `operator-identity`, which
   is the name whose presence in the list invites the conclusion that the
   scanner refuses an operator's name. It does not.
4. A contract nothing reads. The implementation plan specifies a per-row
   evidence identity — for example "the written `theme.name` line (sanitized)"
   — and no acceptance tool checks it. Nothing under `scripts/` or `tests/`
   references the plan by path or names any per-row artefact. The mechanism is
   visible in the validator: `evidence.files` is checked for closure, every
   listed file existing and matching its digest and every file on disk being
   listed, and never against a required-name list. Four live cases were
   therefore complete by every automated measure while missing artefacts their
   own contract named. Recorded on the owning child issues #140, #141 and #149.
   That completeness describes the state before the gaps were closed; all
   four cases have since been amended, and the superseded receipt
   digests are in the reviewer's inspection records.

A fifth is adjacent. `recorded_at` is a property of the captures a receipt
represents, so a receipt's prose can be rewritten with the field legitimately
unmoved, and `evidence.files` carries no digest for `receipt.json` itself —
none of the four receipts lists its own file. Four receipts changed content
this run. The two that filed retained artefacts moved no field at all. The two
that were re-run moved `recorded_at`, but because a new capture was taken
rather than because the content changed, so the field would have stayed put had
only the prose been rewritten. No receipt carries a digest of its own bytes.

**Mechanism.** Each of these passes for a reason unrelated to the property it
claims to establish, and no suite went red for the right reason. Only the first
had a gate that could have caught it and did not; the second went red on one
continuous-integration leg with the defective pattern still in place — the race
lost rather than won — which is how it was found; the last three have no gate
at all, being a vocabulary, a document contract with no tool behind it, and a
field's semantics. What separated the real checks from the theatrical ones was
driving them: removing the guard and watching whether anything went red, and
recomputing a digest rather than reading a timestamp. The reviewer's refusal to
record an inspection they could not prove they had read was the same instrument
pointed at itself.

**Generalizable rule.** The standard this run adopted: a check earns belief
only when something has been shown to break it. For a guard, remove it and
watch the test fail. For an assertion about rendered output, verify the pattern
can match the thing it claims to find. For a document that names required
artefacts, either a tool reads that list or the list is decoration. And prefer
a content digest over a timestamp whenever the question is whether bytes
changed.

## 2026-09-07 — An option space presented after the decision re-opens the decision

**Evidence.** Issue #151 comment 5573347042 and issue #139 comment 5573349097,
both retracted; the corrections are #151 comment 5574191698 and #139 comment
5574191856. The architect's option space is #151 comment 5557445152.

**Mechanism.** The architect wrote a correct option space at 06:25 UTC on
2026-09-06, correctly qualified to `main` at `94b2aaa` and explicitly deciding
nothing. The operator chose option (c) at 13:56 UTC. It was admitted as issue
#157 and merged the same day through pull requests #160 and #163. The next day
the controller re-read the option-space document, did not re-read the decision
record beneath it, and put the same menu back to the operator with option (c)
still described as available and untaken. The operator answered it. The result
was a public record stating that a shipped, advertised feature had not been
built — while the code, the CHANGELOG, the release notes and `DECISIONS.md` in
the same candidate described it correctly.

The document was never wrong. It was a dated snapshot that stayed accurate to
its own commit and went stale silently, because nothing in it changes when the
decision it exists to inform is taken. Reading it felt exactly like reading a
current source.

**Generalizable rule.** An option space is evidence of a pending decision only
until one is made. Before presenting one, check for a decision on the record and
for the child issues and merged pull requests that would exist if it had been
taken — the shipped artefacts are the current source, and the deliberation
document is not.

## 2026-09-07

### A rebase can silently revert a merged consolidation when carrying a pre-split commit

**Evidence**: Pull Request 171 on branch `work/150-f3-twin-binding` widened `CAPTURE_METADATA_SCHEMA.vocabularies` in `scripts/acceptance/v050_receipt.py` to admit `schema` and `schema_version` for `"talaria-live-capture-v2"`, while deleting `test_talaria_live_capture_v2_format_version_is_sole_path` from `tests/docs/test_v061_lineage.py`. This change accidentally un-did the single-path consolidation that had landed on `main` through Pull Request 167 (commit `1f1067e`).

**Mechanism**: Commit `81fcc32` had admitted `schema` and `schema_version` as alternate labels alongside `format_version`. That commit was subsequently split to land urgent acceptance gate repairs directly on `main`: commit `1f1067e` in Pull Request 167 closed the two alternate label routes, established `format_version` as the sole canonical route, and added an explicit test pinning that sole path. However, branch `work/150-f3-twin-binding` retained the pre-split state in commit `197df98` (which carried the held host sentinel work). When the branch was rebased onto `main`, git replayed `197df98` on top of `main`. Because `197df98` touched the exact same lines in `v050_receipt.py` and `test_v061_lineage.py` as `1f1067e`, git resolved the three-way merge cleanly without generating merge conflict markers, replacing the consolidated single-path code and its test with the older three-path code and three-path test. The branch test suite remained green, silently concealing the reversion.

**Generalizable rule**: When splitting a branch into an upstream fix and a held feature, any rebase of the held branch onto the merged fix must inspect overlapping hunks; a clean merge without conflicts does not mean semantic agreement when the rebased commit predates the split.

### An unexercised URL builder constructs something plausible and wrong

**Evidence**: theme downloads from Open VSX 404'd (`talaria/themes/marketplace.py:_file_url`),
while the manifest read through the same builder worked. The builder served both call
sites — the download at line 488 and the package.json read at line 510 — from
`/api/{publisher}/{extension}/{version}/file/{path}`, a route that serves only registry
artifacts. The manifest worked only because the service 302-redirects that one file (which
urllib follows silently); every other in-extension path 404s. Verified live against
dracula-theme/theme-dracula/2.25.1: old theme path 404, unpkg path 200 with 39,820 real
bytes, unpkg package.json 200 with bytes identical to the redirected read.

**Mechanism**: the in-extension files live on the unpkg route under the vsix-internal
`extension/` prefix, so the fix is one shape used by both call sites —
`/vscode/unpkg/{publisher}/{extension}/{version}/extension/{path}` — keeping the
working manifest read working on a direct URL instead of a followed redirect. The
round-trip test drives the real transport against a double implementing the recorded
routing (old theme path 404s, unpkg 200s), so reverting the builder fails the download
without ever naming the new shape. The raw GitHub route never touches the builder —
`convert_page_url` rewrites file pages to raw URLs and direct URLs download as-is —
so it is undisturbed.

**Generalizable rule**: a URL builder that is never exercised against the live service
will construct something plausible and wrong, and the failure surfaces as a 404 that
reads like a missing asset rather than like a client defect. Distrust any fetch path
whose only test fakes above the URL construction.

### A sweep guarded on the leader's liveness misses the grandchild the leader was only a handle for

**Evidence**: a status command that backgrounds a worker (`sh -c "sleep 60 & echo $! >
…; exit 0"`) left that worker alive after a normal exit — the run's investigator measured
the survival on Python 3.12 and 3.13, on the frozen candidate and every release before it.
`talaria/status/runner.py` `StatusRunner.aclose` returned early once the leader's
`returncode` was set, so teardown never signalled the process group; `talaria/ui/app.py`
`shutdown_sources` cancelled the status task without awaiting it, and the only remaining
sweep was that cancelled task's `finally`. Both halves are pinned red-without/green-with:
`tests/status/test_runner.py::test_aclose_sweeps_a_reaped_leaders_group_without_awaiting_the_tick`
fails with the runner change stashed ("a reaped leader's backgrounded worker outlived
aclose()"), and
`tests/ui/test_status_shutdown.py::test_shutdown_sources_sweeps_and_unwinds_a_reaped_leaders_tick`
fails with the app change stashed ("closed the source before the cancelled status tick had
unwound").

**Mechanism**: `start_new_session=True` made the leader's pid the process-group id, and a
backgrounded worker keeps that group alive after the leader exits — asyncio's watcher reaps
the leader within milliseconds, so by teardown the runner holds a *handle* whose group is
still alive. `aclose` treated "leader reaped" as "nothing to sweep" and returned;
`shutdown_sources` treated the cancelled task's `finally` as guaranteed to run. Neither
claim was about its own code: the first was a claim about process state it never checked,
the second a claim about the caller's future, which no callee can check. A cleanup guarded
on the liveness of the object it was handed misses the thing it actually owned — the group.
The `shutdown_sources` comment asserting the call "sweeps without waiting for the cancelled
task to get another turn" and the `aclose` docstring arguing the reaped branch was
unreachable were both true only on the live-leader path, and both survived because nobody
re-measured the premise when the calling sequence was the thing that changed.

**Generalizable rule**: sweep the unit you own (the group), never the unit you were handed
(the leader) — and when a comment argues a branch is safe to skip because some other code
will always run, treat that as a premise that expires with the next caller, not a fact about
the code it sits in; every such premise needs a test that reaches the branch, or it is a
hole wearing a comment.

### A regex measuring a rendered artifact asserts about its own vocabulary, not the render

**Evidence**: `test_the_served_viewport_is_the_rows_on_screen`
(`tests/transport/test_bridges.py`) counted `scrollback \d+` matches in a tag-stripped
screenshot and flaked as `assert 15 == 16` on the Python 3.13 leg. After a settled
follow-bottom, one of the sixteen on-screen rows is the prompt arrival line, which that
regex cannot match — so the count is 15 by construction, and 16 only when the screenshot
wins the race against the scroll. The transport was innocent (its own `served == 16`
passed), the Python version was innocent (16 rows on screen on both), and no other test
left state behind (the prompt line is created inside the test).

**Mechanism**: the test measured the render through a vocabulary the render does not speak
throughout. The repair counts non-blank rendered strip rows inside the transcript region
instead: 16 before the scroll settles (sixteen notes) and 16 after (fifteen notes plus the
prompt line), so the measurement is identical in both race outcomes and the race is gone
rather than waited out. Both halves still bite: serving one row too many fails the served
assert (`assert 17 == 16`), and mounting ten rows in a sixteen-row region fails the
on-screen assert with the flake's own signature (`assert 10 == 16`).

**Generalizable rule**: a test that measures a rendered artifact with a regex is asserting
about the regex's vocabulary, not about the thing rendered, and it will pass or fail on
timing rather than on truth. Count the rendered thing — rows, widgets, regions — in the
units the operator reads it in.

## 2026-09-06

### A caveat tag among capability labels reads as a capability; relocate, don't reword

**Evidence**: the `F1/F2 macOS` footer tag (`talaria/ui/app.py`, Live 22 reviewer round) was
true and still unreadable — sitting beside `F8 pause` and `F9/F10 speed`, it parsed as two
keys doing a thing called macOS, while the chord that works (`ctrl+g`) was absent from the
footer entirely. A third reword inside the same eleven cells could only be differently
unsatisfying: the budget fits one joint claim, and the joint claim is not what the user needs.

**Mechanism**: footer cells can carry a remedy *or* a reason, never both. The fix split them
across surfaces by their nature: the footer names the working chord (`ctrl+g agents`, in the
same chord-label form as every other segment), and the reason lives in the inspector KEYS
section (`talaria/ui/inspector.py:FUNCTION_KEY_NOTE`) — F1 unbound, F2 as ctrl+g's alias,
macOS interception with the system-setting name, deliberately using "consumed", a word the
footer refuses, so the footer-only scope of the guard stays load-bearing. The panel has no
vertical slack for an always-open note: an early version broke
`test_a_focused_diagnostics_row_expands_and_folds_back` (tests/ui/test_inspector.py) on a
Context-region assertion. With only the KEYS row held open, an unfocused roster row stays
one line, its provenance is still readable on focus, and it still folds back. What moves is
the Context section: with rows expanding, the panel takes a scrollbar and the
section shifts — measured at y 6 to 5 and width 32 to 31 at the point the test moves focus on
to the last row. Those figures belong to that focus sequence; a single focus change from a
fresh panel moves nothing, and other orders shift it further. Roster height 3, a missing "0s ago"
substring, and a row that will not fold appear only if the shared row CSS that diagnostics
rows also use is forced to wrap — that is an artifact of the forcing method, not of an open
KEYS note. So the row uses the #144 Option B pattern: one line until focused, full sentences on focus, last
in the keyboard cycle. The test pins the relocation and opens the row, so a future edit can
neither silently drop the caveat nor ship one nobody can read. The live footer now sits at
exactly 80 of 80 cells with no headroom for another chord; a clipped footer fails
`test_ae6_row_is_discoverable`, so overgrowth is caught rather than silent.

**Generalizable rule**: when a hint is incomprehensible at its budget, move it to where its
budget exists instead of compressing it further. Deleting it from the small surface while
placing it on a larger one is relocation, not deletion — and the test must assert the new
location.

### A user-facing string that restates configuration state drifts false; bind its test to the table

**Evidence**: the live footer printed `F1/F2 eaten` (`talaria/ui/app.py`, Live 22 finding).
`F1` is unbound and `F2` is a working alias, so the uniform claim was false for `F2` —
and the existing test pinned the false literal (`assert "F1/F2 eaten" in rendered`), which
froze the defect into the suite rather than catching it.

**Mechanism**: the footer duplicates, in prose, facts the binding table already owns. Prose
and table are edited at different times for different reasons, so they diverge toward
whatever was true on the hardware in front of the last editor. The repair keeps one shared
advisory constant across both footer halves and derives the test's expectations from
`build_app_bindings` (F1 absent, F2 a hidden `toggle_agents` alias, `ctrl+g` the shown
primary) instead of from the shipped wording — so a table change forces the test to
re-examine the footer, and a reword keeps passing as long as it names both keys without
the ruled-out claim.

**Generalizable rule**: any user-facing string that restates owned state needs a test
derived from the owner, not from the string. A literal assert on the string tests only
that nobody touched it, which is exactly backwards when the defect is that nobody did.

### A default gate id makes a release check the wrong release's gate

**Evidence**: `.github/workflows/release.yml`, the "Resolve the acceptance manifest and
gate for this version" step. Before this change it read
`json.load(...).get("gate_id", "v0-1-daily-driver")`.

**Mechanism**: the release workflow is otherwise version-agnostic — it derives the
manifest path from the tag, and takes the gate id from that manifest — so a release
carries its own gating document with it. The one exception was the fallback. A manifest
that omitted `gate_id` did not fail; it silently resolved to `v0-1-daily-driver`, a real
gating document for a shipped release, which by then read READY and had been reviewed by
nobody for the version being released. The failure mode is the dangerous shape: the gate
step passes, the log says a gate was read, and the gate named belongs to a different
release. Every subsequent version would have inherited the same fallback, so the older the
project got, the more misleading the default became.

**Generalizable rule**: a default value is only safe where every possible caller would
have chosen it. A default that names one specific member of a versioned series is a lie
for every other member, and it lies most convincingly when the thing it names still
exists and still passes.

### A queued terminal cause plus a teardown that trusts it was delivered loses the buffer it was going to commit

**Evidence.** ``test_auth_failed_mid_stream_commits_the_partial_reply`` failed on one CI leg of a
Python-free pull request, and the investigator found a data-loss bug, not a flake. The path: a
mid-stream credential death routes through the reconnect dial, and ``_dial(terminal=False)``
published ``auth_failed`` **without** its typed cause — a terminal state with nothing committed
and nothing yet queued to commit it. The reconnect loop's own stop was the one notice that
attached the cause, and it is *queued* (FIFO behind frames) whenever something is iterating the
source. ``LiveSource.close()`` then skipped its typed-cause delivery on the reasoning that "the
domain already committed on whichever typed cause put the source in ``auth_failed``" — true only
when that queued notice had drained first. ``shutdown_sources`` cancels the consumer task
*before* calling ``close()``, so a quit landing in the gap found the cause undelivered,
``_commit_partial_streams`` never ran, and the partial reply the operator had already received
was dropped (R6). The repair pair in ``talaria/transport/source.py``: the non-terminal dial
never publishes a terminal state — the loop decides, on ``failure_kind``, and delivers
``auth_failed`` with its cause once — and ``close()`` now re-delivers the typed cause inline in
the ``auth_failed`` state too, safe because ``set_connection`` commits on a terminal cause
unconditionally and no-ops once the buffers are empty. Pinned both ways in
``tests/transport/test_source.py``: against the pre-fix code the gap test fails with the defect
rendered verbatim — ``('auth_failed', '…401', None)`` delivered, no typed cause ever — and the
re-settled original test now waits for the commit (buffer cleared plus terminal state) rather
than the pre-commit terminal state it used to race on.

**Mechanism.** Two orderings that are each correct alone compose into a hole: typed causes are
queued for FIFO safety against frame content, and teardown cancels the queue's consumer before
running the close that would flush it. Any "already delivered" belief held across that
cancellation is a belief about a channel that no longer exists. The domain's commit is the
mitigation's safety net: idempotent by buffer emptiness, so re-delivering a terminal cause is
free when it is redundant and is the only thing that saves the buffer when it is not.

**Generalizable rule.** Teardown must never assume an in-flight queued notification was
delivered — the delivery mechanism dies before the code that would act on the assumption, so
the assumption must be checked at delivery time (re-deliver; make the consumer of the
notification idempotent) rather than skipped on. And a settle that waits on the state *before*
the effect it asserts is a check that passes the exact thing it exists to catch: wait for the
effect — the cleared buffer, the committed entry — not the flag that merely precedes it.


### An async rebuild that mounts one row per await must be serialized against itself (#146)

**Evidence.** The live rehearsal's recurrence of #146's F-1: the cross-tier model filter drew
adjacent duplicated headings. Probing the tester's own captured catalogue through every one of
1,044 command-name prefixes — and driving the app keystroke by keystroke — found zero duplicates:
the shipped display grouping holds on the deterministic path. The actual mechanism was proven
with two concurrent `apply` calls: `PaletteRegion.apply` mounts one row per `await`, so a
keystroke-driven rebuild and a catalog-landing rebuild that interleave each mount their whole
list into the same container — 21 rows on screen, 11 unique, every heading drawn twice, the
row map out of lock-step. Two adjacent identical headings are one section whose rebuild
happened twice, not a section drawn twice by one walk. The landed fix is both layers
(`talaria/ui/palette.py`): `apply` is serialized by an `asyncio.Lock` — the same trade
`TalariaApp.render_snapshot` documents for its own rebuild — and the heading draw is
membership-tracked rather than adjacency-tracked, so any list order draws each section exactly
once. Both are pinned in `tests/ui/test_slash_palette.py`: the concurrent-rebuild test and the
non-contiguous-order test each fail against the pre-fix code.

**Mechanism.** Textual does not serialize message handlers, so two rapid keystrokes are two
`sync_slash` calls whose `apply` bodies interleave at the first `await self.mount(...)`. The
rebuild's own "remove rows, then mount fresh" pattern is only atomic if nothing else can run
between the removal and the mounts — which is exactly what an unheld lock permits.

**Generalizable rule.** Any async rebuild that removes-then-mounts across awaits needs a lock
before it needs a diff: the bug class is not "the wrong rows" but "the rows of two renders,
interleaved". And when a repaired defect recurs, probe the shipped fix against the exact
reproduction data before assuming the fix was wrong — here the fix held, and the recurrence
was a different mechanism wearing the same symptom.


### A byte-preserving rewrite of a multi-line TOML value needs a span scanner, not a bigger regex (C11/#149)

**Evidence.** Generalizing the theme writer's discipline to the `[status]` keys (issue #149, D8
recorded) hit the case the theme writer never met: `segments` is a multi-line array, so the
"a whole `key = value` assignment" the D8 names spans lines, and the single-line regexes
`_rewrite_theme_name` relies on cannot bind it. The landed writer
(`talaria/config.py`, `_status_value_span` + `_rewrite_status_settings`) finds the assignment
line with a regex and then scans quote-aware from the value's first byte for the closing
bracket, across as many lines as the brackets stay open; a trailing comment after the value
stays outside the span and survives, and an unquoted `#` *inside* the span is refused —
"edit the file by hand" — rather than silently eaten, which is what keeps D8's
"comments and every neighboring byte survive" absolute. `tests/test_config_write.py` pins the
multi-line replace, the comment cases, the interior-comment refusal, and the CRLF conversion
(`test_status_save_preserves_crlf_line_endings`). One defect survived to the tests: the semantic
diff guard compared a caller's `("cwd", "version")` tuple against TOML's parsed `["cwd",
"version"]` list and refused its own correct rewrite — fixed by normalizing the expected side.

**Mechanism.** The safety of the whole write comes from the parse-verify-replace sandwich
(parse before, rewrite, parse after, require `after == before + exactly the requested keys`,
then atomic replace), so any span the scanner mis-measures fails closed as a refusal. That is
why a conservative scanner plus an absolute interior-comment refusal is enough: exotic shapes
(triple-quoted strings, inline status tables) never produce a wrong write, only the designed
"edit the file by hand" outcome.

**Generalizable rule.** For a targeted rewrite over operator-authored files, measure the span
with a quote-aware scanner and make the *comment* the thing you refuse on, not the shape you
reformat — the refusal is a designed outcome, and the parse-verify net turns every
unanticipated shape into that outcome instead of into a corrupted file.


### Every attach route must account for the text it leaves in the composer (C9/#147)

**Evidence.** The first cut of the `/attach` flow staged the bytes, placed the `@file:` chip — and
left the issued `/attach <path>` line in the composer beside it, so the next submit would have
sent the command text as prose with the reference. The drop route had the mirror defect from the
other direction: a dropped path arrives as pasted text, so inserting it literally (the composer's
floor for every paste) would stage the bytes and leave the path as prose beside them. Both are
the same defect: the composer submits what it holds, so a route that puts something there owes
an account of what remains. The repair is `_consume_issued_line` (`talaria/ui/app.py`): the
issued command line is swapped for its outcome (chip for files, nothing for images), and a drop
diverts before the literal insert, confirmed by `test_attach_stages_a_file_chips_the_composer_and_records`
asserting the composer holds exactly `@file:notes.txt`.

**Mechanism.** A terminal drop is indistinguishable from a paste at the framework level, so the
divert rule is conservative by necessity — whole body, one line, names an existing file — and
the confirm dialog ahead of every stage is the safety net for the pasted sentence that happens
to equal a filename. Cancelling stages nothing, which is what makes a false divert cheap.

**Generalizable rule.** When a flow both writes the composer and submits from it, test the
composer's exact contents after the flow, not just the side effect: the side effect passing
while the command line sits beside the chip is a green suite over a broken submit.

### Text twin verification requires capture-time preimage binding, not post-hoc conjunction (#150)

**Evidence.** Conjunction alone allowed a `.png` to be paired with any sibling `.txt` file listed
in `evidence.files`, which proved only that a text file was present when the receipt was signed, not
that it matched the screen cells at render time. Under finding F-3 and the amended privacy contract
(`scripts/acceptance/v050_receipt.py`, `scripts/acceptance/v061_evidence.py`,
`tests/docs/test_v061_lineage.py`), the validator and converter require each screenshot's text twin
to be bound at capture time: the exact twin digest must be recorded in the screenshot PNG's
`talaria-evidence` chunk or in a sibling capture metadata sidecar (`capture.json`,
`<stem>.metadata.json`, `capture-metadata.json`) with preimage class `text-twin`. Cases lacking a
twin remain acceptable only under the explicit compensating control of a recorded human read
(`screenshots_read_by` and `screenshots_read_at`), while cases lacking both or carrying an unbound
twin are refused.

**Mechanism.** The capture-time binding raises after-the-fact twin assembly from writing one
file to writing two consistent ones, and defeats an independent later editor of the twin; it does
not constrain the harness, and the only controls that do are the recorded human read and the fact
that the pixels can be read.

**Generalizable rule.** A multi-modal evidence pair (e.g. image and text twin) cannot rely on
post-hoc directory conjunction for authenticity; the primary artifact must cryptographically bind
the twin's digest at capture time.

### Stopping a timer cannot recall an in-flight tick; every await is a handoff (#158)

**Evidence.** The render timer ticked into teardown and raised `NoMatches` on `#transcript`
roughly one run in three under suite load — on `main` twice, on a branch touching no UI code,
and always where the harness calls `_shutdown()` directly rather than through `exit()`.
`shutdown_sources` already stops the coalescing timer *first* (its own docstring says why), and
`_render_tick` checks `_teardown_started` on entry — and neither closes the window, because a
tick that has already passed those checks is running code, and stopping a timer cannot recall a
callback already in flight. The landed guard (`talaria/ui/app.py`,
`_render_snapshot_locked`, issue #158): the widget queries are wrapped so a missing region is
teardown — caught and returned, the same rule `_refresh_bottom_status_bar` already applied — and
`_teardown_started` is re-checked after every await, because an await is where the teardown task
gets its turn. Pinned both ways in `tests/ui/test_teardown.py`: the widgets-gone case and the
teardown-during-an-await case fail against the pre-guard code and pass with it. The test half —
the one named test in the module that did not await `shutdown_sources()` — closes the common
window and cannot save an in-flight tick, which is why the production guard is the durable half.

**Mechanism.** The interactive path is *mostly* protected by `exit()` setting `_exit` before
shutdown, and "mostly" is load-bearing: the suite detonates instead of the terminal only because
`run_test` never sets that flag. A protection an operator gets by accident and a test harness
does not is not protection; the render path now treats missing widgets as teardown on its own,
whatever the caller did.

**Generalizable rule.** For any timer-driven render in a UI framework with cooperative teardown:
guard the render body, not just the timer — catch the missing-widget query and return, and
re-check the teardown flag after every await, because each await is a scheduling point where
teardown can begin between two regions. And never "fix" the symptom by stretching the timer
interval: that hides the window from the tests that would prove the guard, which is the exact
reason issue #158 rules the stretch out.

## 2026-09-05

### Substring assertions on an un-clipped model string are blind to what a width-bounded panel renders

**Evidence.** The Live 09 rejection for #144: the C5 move put the seam diagnostics rows inside
the inspector panel, which clips every row to one line at widths up to 48 columns, while
`seam_line` (`talaria/domain/compat.py`) puts the whole provenance — including the stale word —
in a trailing parenthetical that starts past index 49. Fresh and stale rows were therefore
pixel-identical in the diagnostics section of the captured frames, at every width. The whole
suite stayed green through the change because every existing assertion checked the un-clipped
model string (`diag_texts`, or `seam_line`'s return value) — the model was correct and the
render was the defect. The repair moves the `[stale]` marker to the front of the row and adds
`test_a_stale_row_leads_with_a_marker_inside_the_panels_window`
(`tests/ui/test_inspector.py`), which drives the app at 120 by 40 and asserts on
`render_line` at panel widths 36 and 48 — the rendered prefix, not the model string.

**Mechanism.** A clipped widget renders a lossy projection of its content, so a test that
asserts on the content before clipping proves nothing about the screen. Substring checks make
this worse, not better: they hold at full length and at every width, so the suite reports
coverage while the operator-facing surface shows a different sentence than the one tested.

**Generalizable rule.** Whenever a row can be clipped — one-line height, ellipsis overflow, a
bounded panel — test the rendered row (`render_line`) at a stated width, not the model string;
a claim about what the operator can see must be measured where the clipping happens.

## 2026-09-05

### Gateway event naming drift and token key aliases must be handled at the boundary, not defaulted to zero (C6/#145)

**Evidence.** Live runs against Hermes Agent revealed `unknown event type: session.usage`
interleaved in normal conversations, accompanied by inspector and status bar context meters
reporting zero token usage. Investigation I5 and inspection of Hermes source (`63279301b`,
`tui_gateway/server.py:13125-13175` and `:3004-3026`) showed the mid-turn ticker daemon emits
`session.usage` carrying `{"usage": {"input": ..., "output": ...}}`. Because `session.usage`
was unlisted in `talaria/domain/decode.py`, it was categorized as unknown noise; and because
`Usage.merged_with` (`talaria/domain/models.py:153`) only looked for `"input_tokens"` and
`"output_tokens"`, any payload using Hermes's standard `"input"`/`"output"` or `"prompt"`/`"completion"`
keys defaulted to zero while asserting `observed=True`. Pinned by `tests/domain/test_session_usage.py`
and `tests/fixtures/events/session_usage.json`.

**Mechanism.** When a consumer expects long-form field names (`input_tokens`) but the provider
standardizes on short keys (`input`), an unmapped dictionary lookup silently falls back to 0. If
that fallback also latches the domain model's observation flag (`observed=True`), downstream
projections cannot distinguish an unobserved metric from a measured zero, turning missing fields
into confident false assertions on screen.

**Generalizable rule.** In domain models bridging external protocol events, accept known provider key
aliases explicitly and only assert a metric is observed when at least one valid measurement field is
present in the wire payload.

### A "keep it visible" rule becomes a duplicate-display defect once the information gains a second home

**Evidence.** Issue #144's operator capture showed the roster, approval-detail, and http-runner
diagnostic lines above the composer carrying stale-probe annotations while the same categories
stayed visible in the inspector's Diagnostics section — a confirmed duplicate, not a movement
between locations. The mechanism was #122's split (`seam_row_stays_visible`,
`talaria/domain/compat.py`): rows classified actionable or stale "stayed" in the status region
*and* lived in the inspector, and `_render_seams`' teardown fallback
(`shown = region_lines if moved else inspector_lines`, `talaria/ui/app.py`) could push the full
board back into the region. The repair deleted the second surface rather than re-classifying
rows: the inspector is the board's only renderer, and the fallback drops the board until the
next paint retries. Pinned by `test_actionable_seam_rows_never_return_above_the_composer` and
`test_with_the_inspector_closed_an_actionable_board_renders_nowhere_inline` in
`tests/ui/test_status_region.py`.

**Mechanism.** A rule written to keep information visible ("actionable rows stay inline")
predates the surface that later made the same information fully visible elsewhere. Once that
second surface exists, the old rule produces two simultaneous copies of the same row, and every
fallback that "restores" visibility recreates the duplicate on its edge path. Classification
cannot fix a duplication problem — only removing one of the surfaces can.

**Generalizable rule.** When information gains a second rendering surface, audit every
keep-visible rule and restore-visibility fallback that targeted the first surface in the same
commit — otherwise the safety rule itself becomes the next reported defect.

### C4 needed no production code: verify behavior first, then write the setup path (#143)

**Evidence.** The C4 status-bar setup unit (item 7 setup path, item 6 apply/restart rule)
landed as docs, a starter script, and tests with zero production-byte changes: script-edits-live
was already pinned (`test_script_edits_take_effect_on_the_next_tick_without_restart`, fresh
exec per tick), every failure outcome already carried a categorical marker, and config
restart-to-apply was already documented and constructed once at startup. The work was a
starting point plus honest boundaries, not a repair.

**Mechanism.** "Verify the existing behavior first" (the child contract's own words) decided
the shape: reading the runner, the contract, and the existing tests before writing showed
all three acceptance behaviors already held, so the unit's risk moved from implementation to
documentation accuracy — the field table had to match the serializer exactly, and the starter
had to render unavailable fields as labelled rather than fabricating them.

**Generalizable rule.** When the contract says verify-first, treat "no code change" as a
possible passing result and say so in the report: a docs-and-tests unit that proves the
behavior holds is stronger than a gratuitous refactor that risks it.

### AST introspection guards break when overriding framework lifecycle methods instead of handling events at the boundary (C7/#146)

**Evidence.** Unit C7 implemented single-dispatch and duplicate-dismissal protection for modal dialogs (`talaria/ui/dialog.py`). An initial implementation overrode Textual's `ModalScreen.dismiss()` to return `AwaitComplete.nothing()` when already dismissed. While runtime behavior passed, `test_read_only_boundary_is_proved_by_ast_keymap_and_command_introspection` (`tests/ui/test_diff_viewer.py:990`) failed: the test's strict AST checks assert that direct imports and function calls match expected frozensets, flagging `nothing` as an unauthorized call and `AwaitComplete` as an unauthorized import. The repair moved the re-entrance guard to the user-input boundary (`on_key`, `_choose`, `_back`) using internal boolean state (`_dismissed`), leaving Textual's standard `dismiss()` untouched.

**Mechanism.** Overriding framework lifecycle methods often pulls in internal framework types (`AwaitComplete`) and framework helper calls (`nothing()`). When AST static analysis enforces an explicit call-graph allowlist for architectural boundaries, adding framework shims fails AST assertions even if the runtime behavior is valid. Guarding re-entrance at the user-input layer (`on_key`) prevents double-invocation while preserving the exact framework call set and import tree.

**Generalizable rule.** When guarding a screen or widget against duplicate event dispatch, guard at the event-handling boundary using internal state rather than overriding framework lifecycle methods that introduce new framework dependencies or call names.

## 2026-09-04

### A seam nobody calls after mount can secretly be an initializer — wiring it live turns its side effects into behavior

**Evidence.** Issue #141's bar-state rule drives `TranscriptPane.set_show_left_offset` from the
active theme; before that, only the constructor ever called it. The method's body carried three
first-time initializations (`peak_descendants = 0`, a fresh `_labelled_blocks` WeakSet,
`_stable_anchor = None`) placed there because `__init__` always calls the method exactly once.
Landing the theme wiring would have made every theme switch reset the descendant high-water mark,
discard the labelled-block memo, and drop the stable scroll anchor — a behavior change no
pre-wiring test could see, because the extra calls did not exist yet. The initializations moved
to `__init__` in the same commit as the wiring, before the method's call count grew past one.

**Mechanism.** A method called from exactly one place accumulates the caller's setup work
because the two bodies run as one in practice. The invariant "runs once" lives in the call
graph, not in the method, so nothing inside the method guards it — and a new caller converts
first-time setup into per-call side effects.

**Generalizable rule.** Before wiring an existing method into a new runtime path, read its whole
body for side effects that were only ever meant to run once, and move first-time initializations
into the constructor in the same commit as the new wiring — not after the first report of a
reset counter or a lost anchor.

### A page URL is not a big file: reject gallery pages before fetching, convert file pages before resolving (C3/#142)

**Evidence.** The v0.6.1 C3 unit found the reported file-page failure mode's trigger in
`resolve_marketplace_source` (`talaria/themes/marketplace.py`): every `http(s)` URL was
treated as a direct raw-file URL, so a GitHub blob page fetched its HTML and died as
`oversized` — telling the operator their small theme file was too big. The repair converts
GitHub file pages to raw URLs and Open VSX extension pages to registry references as pure
string rewrites (no new fetching, every bound intact), and rejects gallery hosts early with
the supported-forms explanation — except `/api/` file paths, which still fetch directly.
Pinned by `test_file_page_url_never_reports_a_small_theme_as_oversized` and
`test_gallery_search_page_yields_supported_forms_not_a_size_error` in
`tests/ui/test_theme_import.py`.

**Mechanism.** Size and parse failures are downstream of a classification decision: once a
page URL is misclassified as a file URL, no downstream message can be truthful, because the
bytes genuinely are oversized HTML. The fix belongs at the classification point, not in the
error prose — though the `oversized` notice still carries a page-vs-raw hint for hosts no
rule recognizes.

**Generalizable rule.** When a user-supplied locator can name either a thing or a page about
the thing, classify page-vs-thing before any network use, and make the unconvertible case
explain the supported inputs rather than downloading the page to discover it is one.

### Any edit under scripts/acceptance permanently reds the v0.5.0 receipt re-verification test on that branch

**Evidence.** The version-agnostic release path (branch `work/060-release-path`) adds
`scripts/acceptance/versioning.py` and extends the receipt validators, as specified. The full
suite then fails `scripts/acceptance/test_v050_harness.py::test_committed_acceptance_receipts_match_current_harness`
with 42 `incompatible harness_commit: acceptance harness files differ from the receipt harness`
errors: `_harness_commit_matches` (`scripts/acceptance/v050_receipt.py:602`) accepts the current
checkout only when `git diff --quiet <receipt-commit> HEAD -- scripts/acceptance` is clean, so
every current or future harness edit — however additive — invalidates re-verification of the
committed v0.5.0 receipts at that HEAD. The v0.6.0 evidence itself is unaffected (12/12 pass,
gate id `v0-6-daily-driver`): the release workflow verifies only the manifest resolved from the
tag, and the candidate check scopes to `talaria`, `pyproject.toml`, `uv.lock`, `src`, so
docs-only commits keep it green.

**Mechanism.** The ancestry rule conflates "the harness that recorded this receipt" with "the
harness directory at HEAD". That is the correct conservatism for re-verifying old receipts, but
it makes the v0.5.0 re-verification test a one-way gate: it can only ever pass on branches that
never touch the harness again. A version bump trips the sibling tripwire the same way — the
`tests/docs/test_v050_release_docs.py` pins assert the live `__version__` against v0.5.0-era
docs, so any 0.6.0 tree fails them until the release-prep owner updates the install guide and
release notes.

**Generalizable rule.** When a test pins committed evidence against the live tree, name the
edit scope that reds it in the test's own docstring, and route the expected red to the owning
branch instead of fixing it locally: receipt immutability means the red is the control working,
not a regression.

## 2026-09-03

### A same-value-silent reactive needs an explicit repaint call after a same-key spec swap

**Evidence.** Issue #124's marketplace import re-registered a rebuilt theme under the
currently-active slug and assigned the unchanged slug back. The live screen kept painting the
old variables: Textual's `theme` reactive only wakes `_watch_theme` on a slug change, so the
new Theme object sat in the registry while nothing repainted. The tester proved it live
(old canvas 43 fills, new 0), and the repair (`_repaint_theme_if_changed` at
`talaria/ui/app.py`, running the framework's own `_invalidate_css` + scheduled `refresh_css` +
`theme_changed_signal.publish` tail) flipped the metrics exactly (new 43, old 0). Pinned by
`tests/ui/test_theme_import.py::test_same_slug_reload_repaints_the_live_screen` plus a
no-misfire gate test for identical reloads.

**Mechanism.** A same-value-silent reactive conflates "assigned the same key" with "nothing
changed", which is correct for selection state but wrong for registry content keyed by that
state. The fix is not a louder reactive (`always_update`) or a mutate-and-restore round trip:
it is a value-compared (`Theme.__eq__`) explicit call of the framework's own apply steps,
fired only on a real same-slug difference.

**Generalizable rule.** Whenever a registry is keyed by a reactive value, a same-key content
swap needs its own change signal — write the repaint test first (asserting the new content is
observable), watch it fail through the silent reactive, then add the explicit apply.

### A lenient theme layer needs a test that feeds it null, not just garbage

**Evidence.** Issue #123's per-category groups layer is deliberately lenient: unknown categories,
unknown tokens, nulls, and malformed colors all fall through at resolution. The first
implementation treated only unknown keys as silent and counted JSON null as malformed, which was
wrong per the contract's "nulls fall through" clause — and the suite caught it before any other
check ran: `tests/themes/test_inheritance.py::test_empty_groups_unknown_keys_and_nulls_fall_through_silently`
failed with `ignores malformed group colors: assistant.talaria.text` where it expected only the
fill notice (`talaria/ui/theme.py`, `_category_group_roles`).

**Mechanism.** A validity predicate (`is_opaque_hex_color`) answers "is this a color" with False
for both "present but wrong" and "explicitly unset", and the caller mapped False to one outcome
(malformed). Null is a third state with its own contract meaning — the sparse layer's spelling of
"unset" — so it needs its own branch before the predicate ever runs, the same way the stored-theme
reader shape-checks groups (`string-or-null`) separately from color validity.

**Generalizable rule.** When a contract names N fall-through causes, write one test input per cause
in a single test — the null input caught a conflation that unknown-key and malformed inputs alone
could never distinguish.

## 2026-09-01

### Receipts that bind to a harness commit forbid squash-merging the release branch

**Evidence.** Every v0.5.0 acceptance receipt records a `harness_commit`, and
`_harness_commit_matches` at `scripts/acceptance/v050_receipt.py:601` accepts it only when it is the
current head or an ancestor of it whose `scripts/acceptance` bytes are identical.
`scripts/acceptance/test_v050_harness.py::test_committed_acceptance_receipts_match_current_harness`
runs that check against the real committed manifest. Both landing shapes were simulated against
`origin/main` before choosing one: `git merge --squash` produced **42 errors**, all reading `receipt
harness is not an ancestor of the current harness`; a true merge commit produced **0**.

**Mechanism.** A squash merge writes a new commit whose only parent is the previous `main`, so every
commit on the release branch — including the one the receipts name as their harness — leaves the
first-parent history entirely. The receipts are then unverifiable on `main` even though not one byte
of evidence, product code or harness changed. Nothing on the branch can detect this, because the
branch is the one place where the ancestry still holds; the failure appears only after the merge, on
the branch that matters.

**Generalizable rule.** When committed evidence names a commit as its provenance, the merge must
preserve that commit's ancestry — merge or rebase, never squash — and the landing shape is verified
by simulating it against the target branch before merging, not inferred from repository convention.

### A shared atomic writer needs a per-caller symlink policy

**Evidence.** Commit `0916045` repaired a write-through escape in the Visual Studio Code theme
importer. Before the repair, a symlink planted at `<config>/themes/<slug>.json` made the shared
atomic-write helper resolve and overwrite its target, even outside the configuration directory. The
repair made `follow_symlinks=False` the helper's default, kept the configuration saver's deliberate
opt-in, and pinned both sides with
`tests/ui/test_theme.py::test_import_replaces_a_planted_theme_symlink_without_writing_through_it`
and `tests/test_config.py::test_save_theme_through_a_symlink_preserves_link_target_and_mode`.

**Mechanism.** One helper served two different contracts. A symlinked `config.toml` is a supported
dotfiles arrangement whose target should be updated; an imported theme path is an output boundary
where following a pre-existing link lets an attacker choose the destination. Making link following
implicit gave the more permissive contract to every caller.

**Generalizable rule.** A shared filesystem writer defaults to not following links; each caller that
needs link traversal opts in and carries a test for both the link and its target.

### Operator-facing key descriptions need one code-owned authority

**Evidence.** Commit `adc8af4` made the `/models` and `/profiles` descriptions in
`talaria/domain/commands.py:419-445` canonical, then made the terminal guide mirror them.
`tests/ui/test_slash_palette.py::test_picker_keys_match_command_rows_docs_and_launch_behavior` reads
the rendered command rows and the guide and asserts the same F11/F12 every-focus routes, while
`::test_focus_scoped_picker_alias_keeps_its_composer_selection_contract` proves that F6/F7 retain
their TextArea selection behavior when the composer has focus.

**Mechanism.** The in-app list and the documentation table were independent statements of one
contract. Repairing either one left the other free to restore the claim that F6/F7 always opened the
pickers, even though Textual's composer owns those keys while focused. The collision survived two
cycles because each surface could be correct in isolation and wrong as a pair.

**Generalizable rule.** Put an operator-facing contract in one code-owned value and test every prose
mirror against that value; exercise behavior separately rather than treating matching text as proof.

### A responsive band sets an initial form, not a permanent minimum

**Evidence.** Commit `1bb6d9e` changed the 20-to-31-column status band to begin with compact
`task_progress` and `connection` segments. The complete resize walk in
`tests/ui/test_status_bar.py:176-202` now proves that both remain at 20 and 31 columns when they fit,
while the rendering loop may still shorten or drop `task_progress` on actual overflow.

**Mechanism.** The earlier implementation pinned `task_progress` to its minimum form throughout the
band. That confused a breakpoint's starting policy with the later overflow policy and discarded
useful information even when the terminal had enough cells for it.

**Generalizable rule.** Responsive breakpoints choose the initial representation; measured overflow,
not the band name, decides subsequent truncation and removal.

### A guard's reach must be tested against the real corpus, and a self-scan is not a gate

**Evidence.** This release produced the same reach defect three times. Before commit `ad3ad26`, every
acceptance receipt enumerator used `*/receipts/*.json`; it found 42 active receipts and none of the
133 receipts under `evidence/<tester>/superseded/<commit>/receipts/`, the only population the
quarantine guard existed to police. Commit `4a23b28` replaced tester evidence-index prose that
restated manifest counts by hand with generated regions derived from the manifest. Then the three
code-review artifacts were prepared for publication with a purpose-built eight-pattern privacy scan
that reported clean, while the scanner this repository enforces rejected the same draft with eight
errors across four files. That result and the subsequent redaction are recorded at
`docs/evidence/adhoc-orch-talaria-v0-5-0/REDACTION.md:10-14`.

Commit `96d9e2c4` closed the third reach defect. The old privacy sweep enumerated only the acceptance
release root, so no file under `docs/evidence/` could reach the detector. `_PUBLIC_EVIDENCE_ROOTS` at
`scripts/acceptance/v050_receipt.py:48-51` now names both publication roots; an absent root simply
contributes no files. The regression
`scripts/acceptance/test_v050_harness.py::test_verify_run_privacy_scans_published_review_evidence`
plants an operator-home-shaped string below `docs/evidence/` and fails if that root is narrowed away.
Measured at `da7ea10`, the shipped gate scanned 1,251 files, including all nine under
`docs/evidence/`, and returned zero errors. The same detector against an isolated planted file below
that root returned exactly one error naming the file; removing it restored zero.

**Mechanism.** In the receipt case, production, validation, and tests shared one shallow glob and
therefore agreed while missing the guarded population. In the index case, the assertion consumed a
sentence typed beside it rather than the manifest that produced the fact. In the privacy case, the
detector was sound but its roots stopped before the directory the release publishes into. The
controller's self-scan added a second failure mode: a check written alongside its artifact inherits
the producer's assumptions and blind spots, so passing it establishes only internal agreement. The
repository-owned scanner was independent of those assumptions and found what the self-scan could not.

**Generalizable rule.** Derive a guard's input from the complete corpus the system publishes,
mutation-test its reach there, and require the repository's independently enforced gate; a producer's
self-scan is preflight, not proof.

### Acceptance evidence is bound by its schema as well as by product-tree identity

**Evidence.** Commit `ad3ad26` made `harness_commit` required in
`docs/acceptance/v0.5.0/receipt.schema.json:7-30` and added
`tests/docs/test_v050_acceptance_records.py::test_receipt_schema_requires_the_drive_time_harness_commit`.
That harness-only change left the shipped product tree unchanged but invalidated every earlier
item receipt, because none of those 42 documents carried the newly required provenance field. The
two install receipts use a different contract and were not invalidated by this schema change.

**Mechanism.** Product-tree identity answers whether the tested wheel contains the same product
bytes. It does not answer whether an evidence document still conforms to the validator and schema
that give the document meaning. Either contract can change independently.

**Generalizable rule.** Decide whether acceptance evidence survives a repair by validating both the
tested product identity and every evidence document against the current evidence contract.

## 2026-08-18

### A determinism check can never assert correctness, and this unit shipped that mistake three times

**Evidence.** U8's gate grew four fleet checkpoints, each comparing one tagged corpus replayed at two
speeds. Three of them turned out to be asserting stability where the plan asked for correctness:

1. The rendered ages. Found while building it — replacing the frame clock with `time.time()` leaves
   BOTH runs rendering identical ages, because `format_age` rounds to whole seconds and two replays
   finish milliseconds apart. Fixed by adding `fleet_ages_come_from_the_corpus_clock`, which compares
   against the corpus instead of the other run (measured under the mutation: 2,105,719 seconds
   against a corpus span of 6).
2. The derived focus. Found by the claim pass. `derive_focus_profile` is a pure function of the
   corpus, so a wrong answer lands identically in both runs. Measured: under five mutations — always
   `""`, always the header's first connection, always the first session named, a connection appearing
   nowhere in the corpus, and first-landing-wins — `fleet_derived_focus` passed **every time**,
   including for the connection that does not exist. Fixed by
   `fleet_focus_names_the_driving_connection`, comparing against a focus the corpus builder declares.
3. The vacuity floor under (1). `ages_within_corpus_span` compares each rendered age against the
   span, and `all()` over an empty sequence is `True` — so a corpus that renders no age at all passes
   the wall-clock check having compared nothing. Nothing in the gate has to change for that to
   happen: moving the focus to a connection carrying no approval empties every wait line.

**Mechanism.** A two-run comparison ranges over *run-to-run variation*. Anything computed from inputs
both runs share — a pure function, a constant, a clock stable to the rounding unit — is outside that
range by construction. The check is not weak; it is measuring a different property than its name
suggests, and the name is what a reader believes.

**And the corpus was the second half of the same defect.** The corpus had no outbound landing frame
anywhere, so rule one of the focus derivation — the rule CR8 had *just* corrected from first-landing
to last-landing — was the one rule the gate never ran. A corpus with two connections can distinguish
at most two of three rules; it now has three, chosen so each rule gives a different answer.

**Generalizable rule.** For every "X is deterministic" check, write down what would happen if X were
deterministically wrong. If the answer is "the check still passes", a second check comparing X
against something computed OUTSIDE the runs is owed — and its ground truth must be declared
independently, never produced by calling the function under test.

### The review channel dropped every lens of a three-lens panel, and the driver found the defect

**Evidence, 2026-08-19.** CR8B was launched as a three-lens panel over v0.4 unit U8B. All three —
the fixture-only-path lens, the claim lens, and the untagged-corpus lens — ran, did real work, and
signalled idle **without returning a verdict**. Each was then asked directly, by name, for its return
value in the specified format. All three idled again with nothing delivered. None appeared in
`ListAgents` while running. This is the third occurrence; CR7 and CR8 each lost one lens the same way,
and in both of those the missing one was the claim lens.

**What it cost, measured rather than asserted.** The driver ran all three passes in-thread and found
a blocking defect none of the earlier rounds would have caught: the line arming U8B's poll timer was
pinned by nothing, so deleting it left the whole of `tests/ui` and `tests/domain` green. KTD2's
cadence — the unit's headline — could have shipped dead in production, which is the exact defect class
U8B was created to close. Had the idle channel been read as a clean panel, it would have merged.

**A second lesson inside the first.** The driver's own first attempt to pin that wiring was itself
insufficient: it asserted "a roster sweep happened", and both scheduled loops call `sweep_connection`,
so a mutation arming the timer with the *other* loop's callback survived. The fix was to give the
connection a freshly probed seam board, leaving the seam loop nothing to do. A test that asserts an
effect two callers can produce does not pin which caller ran.

**Generalizable rule, now with three data points.** A review's verdict is the lenses that returned,
named. An idle channel is a missing verdict, never a clean one, and the pass is re-run — by the driver
if no one else — before the unit is called reviewed. Budget for running every pass in-thread; treat a
delivered lens verdict as a bonus rather than the plan.

### The review channel dropped a lens for the second time, and silence is not a verdict

**Evidence.** CR8's determinism-claim lens never returned. It was asked twice and `ListAgents` showed
no such agent alive. CR7 lost a lens the same way. In both cases the missing return was the *claim*
lens — the pass that attacks what the unit says about itself rather than what its code does.

**Mechanism.** Not diagnosed; the failure is in the review fan-out, not in this repository, and it
presents as an idle channel rather than an error. What matters here is the decision rule, because an
idle channel and a clean verdict look identical from this side.

**Generalizable rule.** A review's verdict is the lenses that returned, named. A lens that did not
return is a missing verdict, and the pass is re-run — by the driver if no one else — before the unit
is called reviewed. Absence of findings is not a finding of absence. Recorded twice now, which makes
it an infrastructure fact rather than an incident: budget for running the claim pass in-thread.

**What that cost, measured.** Running it here found the blocking finding above — five surviving
mutations on a check the unit had already been through one review round for. Had the idle channel
been read as clean, U8 would have merged with a gate check that could not fail.


### A citation is a claim, and this project shipped a false one in five places

**Evidence.** Five sites across `talaria/ui/prompts.py`, `talaria/ui/app.py` and (newly, by copying)
`talaria/ui/needs_you.py` cited `tools/approval.py:3291` and `:3320` as the evidence that Hermes's
approval consumer "blocks only on `None` and `deny` and returns approved for anything else resolved".
Read against the running checkout on 2026-08-18, `:3291` is inside a quote-parsing loop
(`in_single`, `in_double`, character scanning) and `:3320` is the tail of a policy-string function.
Neither is the consumer. The real evidence is `tools/approval.py:3584` —
`if not resolved or choice is None or choice == "deny":` — and the explicit denial branch at `:3679`.
Corrected at all five sites.

**Mechanism.** The claim itself was true; only its address was wrong, which is why nothing caught it
for three units. Tests cannot check a citation into another repository, the prose gate checks that a
claim *has* a citation rather than that the citation says anything, and a reader who trusts the
project does not go and look. It propagated the way false citations do — I copied it into a fifth
site while writing a docstring about not shipping unpinned claims.

**Why it matters more than a wrong line number.** That citation is the evidence for a *safety* rule:
that an empty approval choice is read as approved, which is why `decline_value` exists and why no
control may offer an empty answer. A maintainer who checks the citation, finds a quote parser, and
concludes the rule was invented deletes the guard. A false citation on a safety rule is a loaded
argument for removing it.

**Generalizable rule.** A `file:line` into another repository is a claim like any other and decays
faster than the prose around it, because nothing in this repository moves when that file does. When
prose cites a foreign source, open it. When copying a cited claim, re-verify the citation rather than
the sentence — the sentence is usually right and the address is what rots.

### A parameter that only changes a record is invisible to every test that asserts the wire

**Evidence.** U7's inline answer path passes `declined=selection.action == "decline"` into
`respond_live`. Replacing it with a constant `False` left the whole suite green — 2113 tests — because
an approval decline sends the *same* `approval.respond` an answer does, with `deny` as its choice, so
nothing that watched the socket could tell the two apart. The difference is the verb written into the
transcript, and "approval answered" for a command the operator refused is a false entry in the one
record that says what was allowed. Pinned by
`test_an_inline_decline_is_recorded_as_a_decline_and_not_as_an_answer`, verified to fail under exactly
that substitution.

**Mechanism.** The test suite's centre of gravity for an answer path is what reaches the gateway,
because that is where the damage is. A parameter whose entire effect is on the local record sits
outside that lens by construction — it is not a gap in any one test, it is a gap in the *kind* of
assertion the whole file makes. `respond_live`'s own docstring says as much ("changes **only the
wording written down**"), which reads as reassurance and is actually the warning: the smaller the
blast radius of a parameter, the less likely anything is watching where it lands.

**Generalizable rule.** When a function takes a flag whose documented effect is "only the wording" or
"only the record", assume nothing tests it and check. The parameters most likely to survive mutation
are the ones whose docstrings say they barely matter.

### A capability probe not paired with using the capability trades a true sentence for silence

**Evidence.** U7's condition four asked for production seam probing to go per connection. Reading the
consumer first showed the literal change would be a regression: while a background connection has no
seam board, `connection_notices` (`talaria/domain/queue.py:1425`) emits "capabilities not probed —
nothing is known about what this connection can answer, so its sessions are not in the queue". A probe
alone deletes that line twice over — the board stops being `None`, and the `roster` seam comes back
`present`, which `_seam_notice` (`talaria/domain/queue.py:1456`) reads as "nothing to say". Meanwhile
the only production caller of the roster fold, `_seed_registry`, is reached from
`open_sessions_picker` alone and only ever for the focused profile, so the connection's sessions were
still not enumerated. The fix pairs the two: `TalariaApp.sweep_connection` probes **and** polls in one
round, so the silence is earned. Pinned by
`test_a_background_connection_is_probed_and_swept_together`, which fails when the roster half is
removed (verified by deleting it: the sweep's own assertions fall).

**Mechanism.** A probe answers *can this gateway be asked*; a notice's absence asserts *this gateway
was asked*. They are different propositions, and the notice was reading the first as though it settled
the second. That is R14's failure ("an empty queue must never mean 'we could not ask'") arriving
through the front door: not a queue that lost an item, but a queue that stopped saying it had never
looked. Silence is the most expensive thing a status surface can emit, because nothing about it
records which of the two reasons produced it.

**Generalizable rule.** Before making a capability observable, find what currently says the capability
is unobserved and check what that sentence becomes. If the improvement's only visible effect is that a
true absence-notice disappears, the change is not finished — pair the probe with the use, or leave the
notice a way to keep telling the truth.

### A per-connection counter and a global one are not interchangeable because they agree today

**Evidence.** `TalariaApp._connection_epoch` counts *focused* connects across the whole fleet;
`route_frame` compares a channel's `generation` against the per-connection `arrival_epoch` that every
`TaggedFrame` carries off its own socket (`talaria/transport/connection_set.py:871`). Writing the
first into the second is invisible in a fleet of one — both read 1, then 2, then 3 — and wrong as soon
as a second connection exists or home moves, because a channel stamped with the larger focused counter
makes `generation < channel.generation` true for every frame that connection will ever deliver, so no
inbound event ends a row's staleness again. `TalariaApp._socket_generation` now reads the connection's
own epoch from the set. Pinned by
`test_a_background_rows_liveness_survives_a_busier_focused_connection`, verified to fail when the
call is replaced by `self._connection_epoch`.

**Mechanism.** This is the same defect as U6's round twelve one scope up. There the argument was
replaced by a constant and the suite stayed green; here it would be replaced by a number that belongs
to a different connection, and a single-connection suite stays green for exactly the same reason —
the two numberings coincide in the only configuration the tests build. Coincidence at the test's
scale is not identity at the system's scale.

**Generalizable rule.** When two counters are compared, name what each counts and check that the
answer is the same noun. Agreement in the current configuration is evidence about the configuration,
not about the counters.

### A refusal's stated exit must be reachable from where the refusal is shown

**Evidence.** The needs-you queue's connection-wide fold refused every approval on a connection while
a phantom (an approval whose runtime session id names no registry row) stood on it, and its reason
promised the block "clears when that approval is answered from its own session's view or ages out
unanswered". Both exits were closed off-focus: `age_out_approvals` (talaria/domain/state.py) keeps
every prompt of a non-focused session by its A3 rule, and `prompt_view` renders only the focused
session's cards — a probe showed the phantom surviving 100x `APPROVAL_STALE_AFTER` while age-out took
the operator's live focused approval instead. The fix narrowed the fold on a verified property of the
Hermes core: `resolve_gateway_approval` (`tools/approval.py:2655-2658`) selects entries by id whenever
a `request_id` is present and returns 0 on no match, with the head-pop the structurally unreachable
`else` — so an id-carrying answer cannot land on a phantom's entry and is exempt, a blind answer stays
refused (`UNPLACEABLE_APPROVAL_ON_CONNECTION`, rewritten), and the phantom itself carries a reason
of its own. Pinned by the phantom tests in `tests/domain/test_needs_you_queue.py`.

**Corrected 2026-08-18.** As first written this paragraph named that reason
`PHANTOM_APPROVAL_FOCUS_ITS_SESSION` and said it named "the one exit that exists". Review round eight
found that exit unreachable — no operator action can focus a trimmed runtime id — which is this
entry's own rule turned on its own sentence for the second time. The constant is now
`PHANTOM_APPROVAL_AGES_OUT`, and the exit it names is true because the age-out was made unconditional
(DECISIONS.md, 2026-08-18).

**Mechanism.** The fold's reason was written from the exits' *definitions* (the answer path exists;
age-out exists) rather than from their *guards* (both are focus-scoped). A refusal shown in a
fleet-wide surface inherited a sentence whose truth conditions are session-scoped, so the sentence
was true exactly where the refusal never appears (the phantom's own focused session) and false
everywhere it does. Separately, the refusal's width was set by its worst case (a blind head-pop) and
applied to answers that provably cannot misroute (aimed by id, no fallthrough at the pinned read) —
over-refusal that blocked the operator's live approvals beside a stuck phantom.

**Generalizable rule.** When a blocked-state message promises an exit, test the exit from the state
the message is shown in — not from the state its author was imagining — and scope a safety refusal to
the mechanism that makes the action unsafe, verified at the pinned source, not to the surface it was
first observed on.

## 2026-08-17

### A two-part fix needs a mutation per part, or the inert half gets the credit

**Evidence.** v0.4 unit U6, review round four. The reported defect was an anchor recovery that
silently kept a phantom row key. The repair had two parts: key the lookup on the gateway's
`observed_request_id` rather than the registry's `request_id`, and mark the item
`possibly_duplicate` when no anchor resolves. The comment written beside the first part said the
spelling change was "the whole fix". Mutation testing reverted each part alone: reverting the
spelling passed everything — 47 in the file, 2056 in the whole suite — while reverting the label
failed both legs.

**Mechanism.** The two spellings are equivalent by a fact neither of them states. `request_id` is
the gateway's id whenever one was observed, so on that branch the strings are identical; when none
was observed it is a locally synthesized `approval:<session>#<n>`, which carries colons, while every
gateway id is `uuid4` hex — so the synthesized key can never appear in a map built from gateway ids
and the lookup misses to the same `None` the empty-string guard produces. The spelling is worth
keeping because it states the precondition instead of leaning on that non-collision, but it changes
no behaviour, and no test can distinguish it.

The damage of not knowing that is specific. A comment claiming the inert half is the fix survives
into the next reader's hands, and the next reader simplifying this function deletes the half that
works — the `unanchored` branch — while carefully preserving the half that does not. An equivalent
mutant is not a gap in the tests; it is a measurement, and the thing it measures is which line the
prose should be pointing at.

**Generalizable rule, CORRECTED 2026-08-18 after it produced a defect of its own.** Mutate each part
of a multi-part fix separately, never the fix as a whole. A surviving mutant says **exactly one
thing: the existing tests do not distinguish the change.** It does *not*, on its own, say the line is
inert.

The original wording of this rule said it did, and that inference shipped a false claim. In the same
unit, a mutation replacing a routed frame's connection generation with a constant left all 2083 tests
green; the survival was read as inertness and a comment was written saying the argument "buys nothing
at all". It buys the whole of a registry row's liveness recovery: the constant makes
`stale_generation` true from the first reconnect of every run, so no inbound event ever ends a row's
staleness again. The mutant was a **coverage gap**, not an equivalence, and the comment it licensed
would have led the next reader to delete a load-bearing argument with a green suite.

So a survivor forks into two cases, and which one it is must be **established, never assumed**:

* **Coverage gap** — behaviour differs and no test looks. Write the distinguishing probe, which is
  the test that fails under the mutation. Do not write a test that merely re-asserts the line exists.
* **Equivalent** — behaviour genuinely cannot differ. Declaring this requires **either a
  distinguishing behavioural probe that comes back identical, or a structural equivalence proof** —
  an argument from the code that no reachable state separates the two. A green suite is neither.

Only in the second case does the "move the prose off it" advice apply, and the declaration must carry
its evidence the way the surviving branch in `talaria/domain/queue.py` does. Two claims in this unit
declared equivalence from a green suite alone; both were wrong, one materially.

### Enumerate-then-cite finds the prose defects that reproduce as code defects later

**Evidence.** v0.4 unit U6. Three consecutive review rounds returned findings that were defects in
the previous round's remediation, and an operator ruling of 2026-08-17 required every scope word
already shipped in the unit — "entirely", "gateway-supplied", "never", "only" — to get a `grep`
enumeration of every consumer and every spelling, each site pinned by a test or the claim corrected.
Six claims were swept. Two had already produced the round's code defects. Two more were wrong and
had not yet: "a polled approval is dropped only by rule 1" omitted the settled-tombstone route, and
"no path here fires at a row of unknown status" was true but cited nothing.

**Mechanism.** Each remediation had been scoped by the reproduction the reviewer supplied, then
described in prose with a universal quantifier that was never checked. The prose is the defect
vector rather than a side effect of it: a claim of completeness makes the fix read as finished to
its author, to the reviewer, and to the next editor, so the unenumerated sibling survives every one
of them. Both surviving prose defects in this sweep were of that shape — behaviour that happened to
be right, described by a sentence that would license a wrong edit.

**Generalizable rule.** A scope word in a docstring, comment, or commit message cites the thing that
checks it — the test name, or the enumeration it came from — or it is rewritten without the
universal claim. Where a claim covers several sites, name them as a list rather than counting them,
so the claim can be checked by following it; where an earlier draft undercounted, say so in the
comment, because the undercount is the evidence that counting is not safe here.

### A status word flattened into a prompt's shape is not a prompt, and `kind` cannot tell them apart

**Evidence.** v0.4 unit U6, review round three. `build_queue` in `talaria/domain/queue.py` derives
queue items from three sources, one of them the roster — the fleet poll's per-session status line. A
roster row whose `waiting_kind` reads `approval` produced a queue item with `kind="approval"`,
`command=""`, `observed_request_id=""` and `answerable=True`. Reproduced exactly before fixing:
`source=roster kind=approval key='roster:waiting' cmd='' obs='' answerable=True reason=''`. Pinned by
`test_a_roster_item_is_never_answerable_even_when_its_kind_says_approval` and
`test_a_roster_item_does_not_take_the_head_from_a_real_approval`.

**Mechanism.** The roster does not carry a prompt. It carries a word about one, and that word was
mapped onto the same `kind` field a real approval sets, because both answer the question *what is
this session waiting on*. The answerability rules then read `kind` as though it also answered *is
there something here to answer*, and the lone-approval short circuit returned answerable before
reaching any test for a request id. Answering it would have sent `approval.respond` with nothing to
aim at — and that call pops the gateway's FIFO head with no request id in it, so the operator would
have approved a command the surface never showed them. The second consequence compounded the first:
a roster item and a polled approval both carry `age_is_floor=True`, so the mixed-feed guard read them
as one feed and handed headship to the synthetic item, leaving the genuinely answerable approval
blocked with no path back. The precondition is ordinary rather than exotic — it is every session
Talaria's transport owns but is not focused on, and on a gateway with no approval-detail seam it is
permanent.

**Generalizable rule.** *What an item is about* and *whether it can be acted on* are two axes, and a
classification field only ever carries the first. Where a surface derives actions from items of mixed
provenance, make the second axis a property of the source, not an inference from the type: a
derived-from-a-status-word item is never actionable, and it is excluded from the ordering that
decides which item is next. A one-clause exception inside the answerability rules would have been
re-derived wrongly by the next editor; a rule about the source cannot be.

### A bounded alias cache is an identity map, so eviction does not lose a name — it changes one

**Evidence.** v0.4 unit U6, review round three. A registry row keeps its newest
`MAX_RUNTIME_ALIASES` runtime session ids (`talaria/domain/registry.py:76`, four slots). When a
driven prompt's runtime id aged out of that window, the driven feed keyed the prompt by a session
nothing answers to while the poll keyed the same approval by the durable row, so one approval
appeared twice, both copies answerable and neither flagged `possibly_duplicate`. Pinned by
`test_an_aged_out_alias_does_not_double_a_driven_approval`.

**Mechanism.** The window was sized for display — how many aliases a row shows — and then reused as
the map from a live id back to its row. Those are different jobs with different lifetimes: a display
list may forget, but a lookup that forgets does not return "unknown", it returns a key that is
syntactically fine and refers to nothing. Downstream, an unresolvable key is indistinguishable from a
second session, so the deduplication that compares sessions had nothing to compare and correctly
emitted two items. The recovery is a derivation rather than a second guess: a gateway-supplied
`request_id` is the same string on both sides of the wire, so where the alias is gone the request id
still names the row the prompt belongs to (`_polled_anchors`, consumed by `_feed_a_items`).

**Generalizable rule.** Before reusing a bounded collection as an identity map, ask what a miss
returns. If a miss yields a plausible-but-wrong key rather than a refusal, the bound is a correctness
parameter and not a memory one, and every consumer downstream inherits a silent identity split. Where
a second, unbounded name for the same thing exists — an id the far side supplied — resolve through
that on a miss instead of trusting the key you were handed.

### When correlation is impossible, over-report and label the doubt — never pick one to hide

**Evidence.** v0.4 unit U6, review rounds one and two. Two successive versions of the two-feed
deduplication in `build_queue` (`talaria/domain/queue.py`) each lost a live, human-blocking approval.
The first was a blanket per-session rule: any prompt feed A held for a session suppressed everything
feed B knew about it, so a session where feed A held one approval and the poll returned two lost the
second, and a lone *clarify* suppressed a polled approval. The second — written as the *fix* for the
first — masked one polled approval per uncorrelated driven one. Pinned now by
`test_attaching_mid_wait_hides_no_approval_and_doubles_none` and
`test_a_ghost_feed_a_approval_masks_no_live_polled_one`.

**Mechanism.** The second version is the instructive one, because it looks careful. A driven
approval whose gateway sent no `request_id` cannot be matched to any polled row — that is what "no
request id" means — so the mask consumed polled rows *positionally*. Polled rows arrive in the
gateway's own queue order, so the mask always ate the head. Attaching to a session mid-wait therefore
produced both failures at once: the queue showed one command twice and never showed the other. A
second shape: feed A can hold a prompt the gateway already dropped (it removes an entry on timeout
and on interrupt without emitting anything), and that ghost went on masking a live polled approval
indefinitely — the queue came back empty for a fleet that was blocking on a person.

The repair is not a better guess. It is refusing to guess: polled approvals dedupe by exact identity
only, and where feed A holds an uncorrelated approval the polled rows are kept and flagged
`possibly_duplicate` so the surface states the doubt. The severity is asymmetric and that asymmetry
is the whole argument — showing one approval twice is visible and self-correcting, hiding one is
neither, and on a surface whose job is completeness the hidden one is unrecoverable by the person it
harms.

**Generalizable rule.** Before writing a suppression, ask what proves the two things are the same
thing. If the answer is a count, a position, or an ordering you cannot derive from the data, there is
no proof — emit both and mark the uncertainty. "Deduplicate" is not a licence to drop; it is a claim
of identity, and a claim of identity needs evidence.

### A field nothing reads is not a working field, and the first reader inherits its bugs

**Evidence.** v0.4 unit U6's review, round two. `ConnectionChannel.connected`
(`talaria/domain/registry.py`) defaults to `False`, and the only assignment of `True` anywhere in
`talaria/` was inside `fleet_connection_restored` — a reconnect reducer with no production caller. So
every connection that had successfully polled described itself as disconnected. Nothing noticed
because nothing read the field, until U6's queue notices did — at which point a perfectly healthy
fleet reported "part of the fleet could not be asked" on every render. Pinned by
`test_a_healthy_polled_connection_is_not_reported_as_down`.

**Mechanism.** The field was added with its *transitions* implemented and its *initial state* left to
a default, on the reasonable-sounding basis that the reconnect path would set it. The reconnect path
is the second event in a connection's life, not the first, and nothing wrote the first. A dormant
false premise costs nothing while unread; the first consumer pays all of it at once, and pays it as
an always-firing warning, which is worse than no warning because it trains the reader to ignore the
line.

The fix records the evidence rather than the assumption: a successful roster poll sets `connected`,
and that line is reached only because a reply came back.

**Generalizable rule.** A boolean whose `True` branch is written by exactly one reducer is a boolean
with one half implemented. When adding state that nothing reads yet, write the test that reads it —
or expect the first real consumer to discover that the field has never once been true. And when a
warning can fire on a healthy system, that is a defect in the warning, not a conservative default.

### A docstring that asserts a property the code lacks is worse than no docstring, because it is read as evidence

**Evidence.** v0.4 unit U6's review. `approval_block_reason`
(`talaria/domain/queue.py`) opened with "**One function, three callers, and that is the point**" and
named `respond_to_prompt` as the third. There were two: `respond_to_prompt`
(`talaria/domain/state.py`) re-spelled the same two branches inline and never called it. The commit
message and a `DECISIONS.md` entry repeated the claim. The reviewer demonstrated the two disagreeing
— settle the head approval after an ambiguous outcome and the queue offers the second while the
registry refuses it. Fixed by having the registry call the shared function, and by counting settled
approvals in the head-of-queue accounting; pinned by
`test_the_queue_never_offers_an_approval_the_registry_would_refuse`.

**Mechanism.** This is the third appearance of one defect class in this run — U3's protection keys,
U4's displaces-a-client predicate, and now this — but the new part is *why it survived a unit that
knew about the class*. The unit had read the earlier lessons; it wrote the shared function; and it
then wrote a docstring describing the design it intended rather than the code it shipped. Everything
downstream treated that sentence as the check. The class of bug the sentence warned about was
sitting in the same diff.

There is a second, quieter half. Unifying the two spellings turned out to have **no behavioural
signature**: the inline copy computes the same answers, so reverting it passes every test. It is an
equivalent mutant, and claiming a pin for it would have been the same failure one level up. What
does bite is an agreement test driving both readers over the whole rule space — measured, not
assumed: a *divergent* clause on one side fails it, a merely redundant one does not.

**Generalizable rule.** A docstring may describe what code does; it may not assert a relationship
between this code and code elsewhere without something that checks the relationship. "One function,
N callers" is a claim with an arity — count them, or do not write the number. And when a repair is
structural rather than behavioural, say the mutation survives instead of finding a test that appears
to cover it.

### A deduplication rule must suppress only what it can show is a duplicate

> **Partly superseded the same day** by "When correlation is impossible, over-report and label the
> doubt" above. The diagnosis here is right and the remedy it describes — masking one polled approval
> per uncorrelated driven one — was itself wrong, and lost a live approval in a different way. Kept
> rather than rewritten, because the sequence is the lesson: the second rule was narrower than the
> first, sounded principled, and still guessed. The two tests named below now assert the *third*
> rule's behaviour and their bodies were rewritten with it.

**Evidence.** v0.4 unit U6's review. `build_queue` (`talaria/domain/queue.py`) suppressed **all** of
feed B for any session feed A held any prompt for. A session where feed A held one approval and the
`approval.pending` poll returned two lost the second entirely — Talaria had fetched it, stored it in
`approval_detail`, and left it off the surface with no notice that anything was withheld. A single
`clarify` in feed A suppressed a polled approval for the same session. Pinned by
`test_a_polled_approval_feed_a_does_not_hold_still_reaches_the_queue` and
`test_a_driven_clarify_does_not_suppress_a_polled_approval`.

**Mechanism.** The blanket rule was reasoned backwards from the case that needed it. Two shapes
genuinely double: a roster row's flattened `waiting`, which carries no request key and so can never
be matched by identity, and a driven approval whose gateway sent no `request_id`, leaving feed A
with a synthesized key. Both are real, and "the session is covered" is a correct suppressor for
*those*. It is not a suppressor for a prompt feed A has never seen — feed A is the better record of
a prompt it holds, and no record at all of one it does not. The narrowed rule masks a roster item per
session and masks one polled approval per *uncorrelated* driven approval, and nothing else.

**Generalizable rule.** Write a dedupe as "this specific thing is the same thing as that specific
thing", never as "this whole bucket is covered". A bucket rule fails silently in the direction of
dropping real work, and on a surface whose job is completeness, a silent drop is the one error that
cannot be noticed by the person it harms.

### Surfacing a failure is not settling one — and a render-pass dispatcher turns the difference into a loop

**Evidence.** v0.4 unit U6. `TalariaApp.answer_terminal_read`'s unavailable branch
(`talaria/ui/app.py`) wrote a local note, discarded its in-flight marker, and returned — leaving the
prompt in `state.prompts`. `_answer_unattended_prompts` dispatches every unanswered terminal-read it
sees on every render pass, so the next tick found the same prompt and wrote the same line again.
Pinned by `test_an_unavailable_projection_settles_the_prompt_instead_of_re_dispatching`
(`tests/transport/test_bridges.py`), verified to fail when the latch is removed: the prompt is still
registered, and a second dispatch writes a second failure entry.

**Mechanism.** The registry has three exits for a prompt — answered, expired, restored — and this
path took none of them, because the failure was local rather than something the gateway said. The
code even documented the invariant it was breaking, three lines up: "this dispatches on sight, so the
bound is that every outcome settles the prompt". `latch_unservable_prompt` now takes the third exit
explicitly: out of `prompts`, tombstoned in `flushed_prompt_ids` so a late restore cannot resurrect
it, and one sentence written to both the transcript and the session's registry row.

**Generalizable rule.** Any surface that dispatches from a *state* rather than from an *event* makes
"I told the operator" and "I finished" different things, and only the second one stops the work. When
a failure path is added to such a dispatcher, ask what removes the item from the state that caused
the dispatch — if the answer is "the next successful attempt", there is no such attempt for a failure
that is permanent.

### The gateway's `waiting` word does not cover approvals, so a trigger keyed on it never fires

**Evidence.** v0.4 unit U6, from U1's topology verification
(`docs/analysis/2026-08-17-v0-4-topology-verification.md`). `_session_live_status` consults only the
`_block()` prompt registry — clarify, sudo, secret, terminal.read, preview.read, window.read,
mcp.setup — while approvals live in `tools/approval.py`'s `_gateway_queues`, which that function
never reads. An approval-blocked session therefore reports `working`, because its turn is in flight.

**Mechanism.** KTD11 gated `approval.pending` on rows reporting `waiting`, to avoid warming a lazy
agent build. Read against the actual status derivation, that gate would have fired for every kind
*except* the one the call exists to fetch. The operator's ruling of 2026-08-17 widened it to
waiting-or-working, which keeps the safety property intact — a `working` row's agent is live by
construction, and `idle`, `starting` and lazy rows stay excluded — and is checkable by reading
`APPROVAL_DETAIL_TRIGGER_STATUSES` and `approval_detail_due()` in `talaria/domain/queue.py`.

**Generalizable rule.** A gate keyed on a status word is a claim about how that word is *computed*,
not about what it means in English. Before gating on one, read the function that assigns it and check
that the thing you are gating for is among the inputs.

### Two readers of one wire will drift apart, and the second one inherits the first one's fixed bug

**Evidence.** v0.4 unit U5's review, round two. `_probe_exchanges` in
`talaria/domain/compat.py` accepted any inbound recorded frame carrying a top-level `id` as a reply
to a probe. `talaria/transport/rpc.py`'s live correlator does not — its `resolve` checks the whole
envelope, and its docstring records, in the past tense, the incident that put the check there.
Pinned by `test_an_event_carrying_an_id_is_not_graded_as_a_probe_reply` and
`test_an_event_with_neither_result_nor_error_demotes_nothing`
(`tests/domain/test_probe_replay.py`), both verified to fail when the envelope check is removed.

**Mechanism.** The gateway sends event payloads with ids of their own —
`{"type": "tool.complete", "id": "1", "result": {…}}` is the recorded shape — and Talaria's request
ids are decimal strings counting from one that restart at every reconnect, so the collision is
ordinary. The live correlator learned this the expensive way: such an event once resolved an
in-flight `session.interrupt` as a confirmed success and drove a turn to `cancelled`. The replay
reader, written months later against the same wire, reproduced the pre-fix reading exactly — an
event graded against the roster's pinned signature, condemning a seam it was not about and
discarding the genuine reply, which arrived to find its pairing already consumed.

Nothing about the second reader was careless. The rule simply lived in one reader's method body,
where the other could not see it. The fix moves the predicate to `talaria/domain/decode.py` and has
both call it, which is the same repair this unit had already made for the redaction policy one layer
down.

**Generalizable rule.** When a live path and a replay path read the same bytes, every rule about
what those bytes *mean* belongs in a shared function, not in whichever path learned it first. A bug
fixed in one reader is not fixed in the wire's other reader, and the second one will be written by
somebody who never saw the incident. Ask of any wire predicate: who else reads this, and are they
reading it the same way?

### A field whose value changes with no event behind it is never repainted

**Evidence.** v0.4 unit U5's review, round two. `TalariaApp._render_seams` had exactly one caller,
on the statement immediately after a probe round folded in, with no await between them — so every
seam row was drawn at an age of exactly zero and the text stayed frozen until the next round drew it
at zero again. The `stale` wording the renderer already knew how to write could not appear on
screen. Pinned by `test_a_painted_seam_line_grows_older_and_eventually_says_stale`
(`tests/transport/test_seam_probes.py`), verified to fail when the repaint is removed from the
render tick.

**Mechanism.** Every other thing on that row changes because a frame arrived, and the render tick is
driven by frames arriving. An age changes because time passed, which no frame reports. This is the
same shape as the approval age-out sitting *before* the dirty check in the same tick, for the same
reason written down two units earlier — and the seam board did not get the treatment because the
board's clock argument made it look like the age was already being computed fresh. It was: once.

The repaint probes nothing, which is what makes it legal under a cadence rule that says *never per
render*: that rule governs opening sockets, and drawing a line from a pure function over a board and
a clock opens none. The two verbs were worth separating explicitly, because "never per render" read
as a ban on repainting is what left the constant on screen.

**Generalizable rule.** For any rendered value, ask what makes it change. If the answer is "time",
it needs a repaint on the clock, not on the event that created it — and if a cadence rule forbids
doing something per render, check whether it forbids the *work* or merely the *side effect*.

### A default that is right thirteen times in fourteen is worse than no default

**Evidence.** v0.4 unit U5's review, round one. `MethodVerdict.blocks_daily_driver` in
`talaria/transport/compat_check.py` carried a `True` default; one of the module's fourteen
construction sites omitted the field, and the entry that branch grades is `session.active_list` —
the only probed method whose pinned fixture is bare *and* whose baseline sets the flag `False`. So a
gateway with no roster method reported as a compatibility gap instead of naming a disabled seam,
which is the exact outcome KTD4 and the field's own docstring exist to prevent. Pinned by
`test_an_absent_roster_names_a_seam_without_condemning_the_gateway`
(`tests/transport/test_compat_baseline.py`), verified to fail when the flag stops being copied from
the entry.

**Mechanism.** Three of the verdict's fields are copies of the baseline entry, and every return
statement was spelling all three out: fourteen sites times three fields, and one of the forty-two
was missing. The default made the omission legal, and it made it silent — the value it supplied was
correct for thirteen of the fourteen, so nothing anywhere looked wrong. The full battery was green
with the defect shipped.

Two things had to go wrong together for it to survive review-quality tests, and both are worth
naming. The behavioural test that would have caught it was *narrowed* in the same diff, from the
whole probe set to the probe set minus the two fleet methods, with a docstring saying the excluded
cases were covered separately — a claim that was true of one of the two. And the test that did name
the flag asserted it on the baseline **data**, proving only that somebody typed `False` in the
table, never that the prober's output carried it.

**Generalizable rule.** When a field is a copy of something the caller already has, copy it in one
place and make the field required; a default exists to be right when nobody thought about it, so a
default whose wrong case is silent is a bug with a waiting period. And when a parametrized set is
narrowed, the dropped cases stop being tested unless something picks them up **by name** — write the
replacement's name in the docstring, not the file it might be in.

### A JSON-RPC id is not a durable name, and a map built over a whole log can grade a reply against a request sent later

**Evidence.** v0.4 unit U5's review, round one. `seam_board_from_recording` in
`talaria/domain/compat.py` correlated recorded replies to recorded requests by JSON-RPC id, using a
map built over the entire recording with last-write-wins. Pinned by
`test_a_reply_is_graded_against_the_request_it_answers_not_a_later_one`
(`tests/domain/test_probe_replay.py`), verified to fail when the pre-built map is restored.

**Mechanism.** The correlator restarts its id counter at every reconnect, deliberately — its own
docstring says reuse is the condition the epoch guard exists for, so making reuse impossible would
quietly retire the guard. A frame-log record carries no epoch of its own, so a recording spanning a
reconnect holds the same id twice for two different methods. Because the map was built before any
reply was graded, the *later* request won: a reply could be attributed to a call that had not been
sent when it arrived. The rendered output carried the proof of its own mistake — the roster seam
read `absent` with the detail `unknown method: approval.pending`.

The fix walks the log in order and lets an id be outstanding for one request at a time: an outbound
frame reusing an id supersedes whatever that id meant before, and a reply consumes the request it
answers. An unanswered probe at the end of a recording then claims nothing, which is the honest
reading of a log that stops mid-exchange.

**Generalizable rule.** A correlation key that is only unique within a connection is not a key
across a recording of several. Before matching on an identifier, ask what resets it — and if the
answer is "a reconnect", either carry the epoch in the record or consume the pairing in stream
order. Building the index over the whole file first is what converts a reuse into a time-travelling
match.

### A refusal is stronger evidence of presence than a success, when the success would cost something

**Evidence.** v0.4 unit U5, the seam probes (`talaria/domain/compat.py`'s `presence-only`
classification and `talaria/transport/compat_check.py`'s `probe_presence`), pinned by
`test_a_refused_bare_approval_pending_proves_presence` (`tests/transport/test_seam_probes.py`),
verified to fail when the refusal-proves-presence branch is changed to report `missing`, and again
when the probe is changed to send a session id.

**Mechanism.** `approval.pending` cannot be probed the ordinary way. Its handler resolves the session
through `_sess`, and `_sess` waits on `_wait_agent` — so a probe carrying a real session id warms
that session's agent build (MCP discovery, model metadata, a skills scan: tens of seconds on a cold
start) purely to find out whether a method name is registered. Called with no parameters at all, the
same handler misses on the empty session id and refuses `4001 session not found` *before* reaching
the warming path. That refusal is a complete answer: only an unregistered name produces `-32601`, so
any other error proves a handler ran. U1 measured both answers on this machine's wire.

**Generalizable rule.** When calling a capability to test for it has a side effect, look for the
cheapest request the handler is *guaranteed to reject*, and read the rejection code. A method that
refuses you has told you it exists.

### Absence needs two calls, not one, wherever one status code does two jobs

**Evidence.** v0.4 unit U5 (`_reask_bare` in `talaria/transport/compat_check.py`, and the
`parameterized=` branch of `classify_recorded_reply` in `talaria/domain/compat.py`), pinned by
`test_a_parameterized_failure_is_reasked_bare_before_absence` and
`test_a_recorded_parameterized_method_not_found_is_not_read_as_absence`, both verified to fail with
the re-ask removed. Closes the `absent_capability` misdiagnosis carried in
[QUEUED.md](QUEUED.md) since 2026-08-07.

**Mechanism.** The recorded defect was an HTTP one: Hermes returns 404 both for "this route does not
exist" and for "this route exists but that profile does not", and the client picked the rarer
reading, telling an operator to upgrade Hermes when they had mistyped a profile name. The JSON-RPC
probe path had the identical shape available to it — a request that carries parameters and comes back
`-32601` says nothing about which half failed until a parameterless call is made. The fix is the same
sentence in both places: absence may be claimed only after a bare re-ask also refuses, and a bare
re-ask that is *not* refused reclassifies the failure as the probe's own.

**Generalizable rule.** Before a client blames a server for lacking a capability, it has to have asked
a question that could only fail for that reason. One status code doing two jobs is not evidence for
either.

### A checkout revision is not the revision the process is running

**Evidence.** U1's live verification (`docs/analysis/2026-08-17-v0-4-topology-verification.md`),
relied on by U5's baseline entries: the checkout at the Hermes install is `7095e23eb`, the process
serving the WebSocket Talaria dials is executing `91a545ab1`, and the two differ by 19 registered
methods including `approval.pending`.

**Mechanism.** A Python process executes the code it imported at start. The checkout advanced by a
fast-forward merge seven days after those processes started, so reading the working tree answers a
question about the *next* restart, not about the wire.

**Generalizable rule.** Check a serving process's start time against the revision before treating a
source read as evidence about a running system.

## 2026-08-17

### One fact, two structures, and only one of them gets re-anchored

**Evidence.** v0.4 unit U4, the fleet-scoped answering bookkeeping
(`talaria/domain/state.py`: `begin_fleet_answer`, `FleetState.answering_keys`), pinned by
`test_an_in_flight_answer_survives_rebind_then_alias_churn` (`tests/domain/test_fleet_focus.py`),
which was verified to fail when the re-anchoring in `_rebind_durable` is removed.

**Mechanism.** U3 left two protection sets on the fleet root — rows holding queue items, rows with
an answer in flight — and its own review had already established that protection needs *two*
mechanisms: read-time resolution through the alias map, and re-anchoring at the one place a row's
key changes. U4 needed a third thing from the answering half that the queue half does not need: the
identity of the individual answer, `(profile, session, request key)`, so two answers against one
session can end independently. The obvious shape is a set of answer keys *beside* the set of row
keys — and that is a second structure holding the same fact, in a codebase whose recorded defect is
that a protection recorded in one structure stopped resolving because the other one changed
underneath it. It was built as one mapping instead, answer identity to row key, with the row-key
set derived from its values. `_rebind_durable` re-anchors exactly one thing.

**Generalizable rule.** When a fix's history is "two correct mechanisms, each undoing the other",
the next feature in that area should reduce the number of places the invariant is written down, not
add one. A derived view costs nothing at runtime and cannot drift from what it is derived from.

### A late frame from a replaced connection is an observation, never an all-clear

**Evidence.** v0.4 unit U3, the fleet router (`talaria/domain/state.py`, `route_frame`), pinned by
`test_stale_generation_frames_never_unstale_a_row` (`tests/domain/test_registry.py`). U2's review
had flagged the hazard for this unit: a profile's correlator epoch restarts when `ensure` rebuilds
that profile's source, so `(profile, epoch)` is not globally unique across a reconnect — a slow
consumer can hold an old-generation and a new-generation frame with equal epochs.

**Mechanism.** The registry clears a row's stale-since on any fresh observation, because a fresh
observation is exactly what R20 says ends staleness. But a frame that crossed a socket the
transport has since replaced is *dated* evidence arriving late: the gateway did emit it (so the row
records `last_event_at` honestly), yet it proves nothing about the current source, so letting it
clear `stale_since` or `disconnected` would render a dead connection's row as live. The router
therefore takes the transport's per-profile *generation* counter, not the epoch, as connection
identity: a frame whose generation is below the channel's current one updates the observation
fields and leaves every staleness marker in place.

**Generalizable rule.** When one identity counter can restart, comparisons across the restart need
the outer counter that doesn't — and evidence must be split by what it proves: a late frame proves
the event happened, not that its source is still alive, so it may update history and must not
update liveness.

### A `MULTILINE` regex and a whole-document regex, mixed, silently rewrote the wrong credential

**Evidence.** v0.4 unit U2, `talaria/transport/refresh.py`. `talaria refresh-credential` with no
`--profile` — the default-profile refresh — overwrote a *named* profile's token in a credential file
whose first table was `[profiles.<name>]`, leaving the default profile's own entry untouched. Caught
by `test_refreshing_the_default_profile_never_edits_a_profile_table`
(`tests/transport/test_refresh.py`) on the first run of the new test, before the command shipped.

**Mechanism.** Two patterns in the same function disagreed about what a line is. `_TOKEN_LINE` was
compiled with `re.MULTILINE`, so its `^`/`$` anchor to *line* boundaries and it matches a `token =`
assignment anywhere in the document. `_TABLE_HEADER_LINE` — added beside it to find where the
top-level section ends — was compiled **without** the flag, so its `^`/`$` anchor to the whole
string and it matched nothing in any multi-line file. The boundary search therefore always answered
"there is no table header", the rewrite window became the entire document, and the MULTILINE token
pattern found the first `token =` line in it, which in a fleet credential file belongs to a profile.
The failure is invisible on the file shape the feature was developed against (a top-level `token`
first) and appears only on the shape the feature exists to create.

**Generalizable rule.** When two regexes divide one document between them, compile them with the
same flags or the division is a fiction — and write the test for the *new* file shape before the old
one, because the shape a feature introduces is the one its author has not been staring at.

### The checkout is not the process: a pinned read must pin what the server imported

**Evidence.** v0.4 unit U1's live drive
([docs/analysis/2026-08-17-v0-4-topology-verification.md](../analysis/2026-08-17-v0-4-topology-verification.md)):
the Hermes checkout stood at `7095e23eb`, but the process serving the websocket Talaria dials had
started seven days before the checkout advanced there, so the wire behaved as `91a545ab1` — no
`approval.pending` (`-32601` on the wire, present in the checkout at
`tui_gateway/methods_prompt.py:1448`), no activate-reply hydration (verified live: an activate
during a pending clarify returned `status: "waiting"` with no `pending_clarify` key, while the
checkout hydrates at `tui_gateway/server.py:8708-8711`), no approval `request_id`.

**Mechanism.** A long-lived Python process executes the modules it imported at start; a later
`git merge` in its checkout changes the working tree, not the process. Reading the tree and
calling it "the running revision" silently attributes post-start commits to a pre-start server —
a wrong *positive* finding, which reads exactly as confidently as a verified one. The tell was a
live reply contradicting a line-numbered source citation; the resolution was `ps`'s process start
time against the checkout's reflog dates.

**Generalizable rule.** Before citing a source revision as "what the running system does," check
the serving process's start time against that revision's landing time; if the process predates the
revision, the wire is the older code and every claim must say which of the two it is about.

## 2026-08-12

### A hand-tuned timer is a timing window with two silent failure modes, not a margin

**Evidence.** Unit C2's first implementation opened the slash palette from `on_text_area_changed` — the
handler its own plan names and rejects — and suppressed the resulting programmatic-write opens with a
`_suppress_sync` flag cleared by `set_timer(0.01, ...)` in six places. Changing only that delay, with no
other edit, across `tests/ui/test_slash_palette.py` and `tests/ui/test_composer_history.py`: 0 seconds
gave 20 failed / 3 passed, 0.005 seconds gave 23 passed, 0.01 seconds (as shipped) gave 23 passed, and
0.5 seconds gave 9 failed / 14 passed. The zero-delay run also took down four of unit C1's already-merged
history tests. Independently, the code review found that moving the caret left after typing `/mod` left
the palette active, so Up, Down, Enter, Escape and Tab stayed rebound while the operator moved around
inside their own text (`talaria/ui/composer.py:93` at commit `f6d042e`).

**Mechanism.** Failures on both sides is the tell: clear too early and a history recall opens the palette,
which the plan's third root ruling forbids; clear too late and typing a slash does not open it at all,
which is the unit's entire purpose. Nothing holds the message pump inside that window on a loaded machine
or a slow continuous-integration runner. The caret defect is the same root cause seen from the other
side — a text-change watcher cannot observe a caret move, because no text changed. Both symptoms trace to
one decision: the trigger was placed on the text-change event rather than the key path. The obstacle that
pushed the first implementation there is real — `TextArea` updates its document *after* `super()._on_key`
returns, so reading `self.text` inside the handler gives the text before the key — and the way through it
is to *compute* the resulting text from the pending key rather than read it back: a printable character
inserts at the caret, backspace and delete remove one character, any caret-moving key leaves the text
alone and closes the palette, and an unanticipated key closes it. The repair (`50d31ec`) deleted the
watcher, the flag and all six timers; `set_timer`, `_suppress_sync` and `on_text_area_changed` now return
zero matches in `talaria/ui/composer.py` and `talaria/ui/palette.py`.

**Generalizable rule.** When a workaround has a tuned constant, vary it in both directions before trusting
it: a real margin fails on one side only, and failures on both sides mean the constant is holding a race
rather than absorbing one. Prefer computing the state a pending event will produce over reading it back
after the framework has processed the event.

### A defensive handler must not catch the exception class the code was repaired for

**Evidence.** Unit C2's header-click repair replaced `row in getattr(event, "chain", [])` — where
`Click.chain` is Textual 8.2.8's integer click count, so the membership test raised
`TypeError: argument of type 'int' is not iterable` — with an ancestry walk, and wrapped that walk in
`except (AttributeError, TypeError): continue` (`talaria/ui/palette.py`, commit `50d31ec`). Mutation
testing found the guard: with it present, restoring the original `chain` membership test left
`test_palette_header_click_does_not_crash` green; with it removed, the same mutation turns the test red,
and the palette and history suites still pass at 27.

**Mechanism.** Neither arm was reachable — `ancestors` is a list of widgets and `getattr` supplies a
default — so the handler's only effect was to swallow the one error class this branch exists to prevent.
The regression test could not have detected a reintroduction. This is the release's recurring shape once
more: a signal whose failure mode is indistinguishable from success.

**Generalizable rule.** Name the exception you expect, and check that the name is not the failure you are
guarding against. A regression test is only load-bearing if the defect it pins can still reach it —
mutate the fix and watch the test go red, because a green test proves nothing about a mutation that never
arrived.

### TextArea's backspace is async and programmatic writes must not open the palette

**Superseded 2026-08-12 by the two entries above.** The mechanism this entry recommends — driving the
palette from `TextArea.Changed` and suppressing programmatic writes with a timer-cleared flag — was the
rejected mechanism, and it shipped a timing window with a floor and a ceiling. The observation about
`TextArea` updating its document after `super()._on_key` returns is still correct and is why the entry is
kept; the conclusion drawn from it is not. Compute the predicted text on the key path instead.

**Evidence.** Implementing C2's filterable slash palette (`talaria/ui/palette.py`, `talaria/ui/composer.py:132`) against the plan's three root rulings. The first implementation drove the palette from `ChatTextArea._on_key` by reading `self.text` immediately after `await super()._on_key(event)` and by checking `self.text` in `Composer.text`'s setter. Typing `/` opened, but backspace on `/` left `self.text` as `'/'` inside the handler while `app.composer.text` outside already read `''` — the palette stayed open until an extra key, and `test_ae1_leading_slash_predicate`'s programmatic `app.composer.text = "/models"` opened the palette because `on_text_area_changed` fired after the setter had already cleared the suppress flag. `test_sessions`'s `open_sessions` helper (`app.composer.text = "/sessions"` then `Enter`) inserted `"/sessions "` instead of submitting because `on_focus` reopened the palette on the programmatic text.

**Mechanism.** `TextArea` updates its document for `backspace`/`delete` after `super()._on_key` returns, not during it — `await super()._on_key` still saw the old text, even after `await asyncio.sleep(0.1)`. The fix was to drive the palette from `TextArea.Changed` (`on_text_area_changed` on `ChatTextArea`), which fires after the document has actually changed, and to distinguish typed from programmatic at the setter: `ChatTextArea` sets `_suppress_sync = True` before `self.text = new_text` for history recall and `Composer.text`'s setter does the same for any `composer.text = ` write, holding the flag until `set_timer(0.01, ...)` clears it after the `Changed` message has been delivered. `on_focus` was made a no-op for opening (ruling 3) and `render_catalog` was changed to catch `ScreenStackError` as well as `NoMatches` because `self.palette` raises `ScreenStackError` before the screen is mounted, not `NoMatches`.

**Generalizable rule.** A widget that mutates its own document asynchronously cannot be polled immediately after `super()._on_key` — the palette must be driven from the change event, and programmatic writes must be suppressed at the setter that does the write, not at the watcher that sees it. A timer that clears the suppress flag too early reopens the palette on the next programmatic write.
### A redundant path that is invisible, over-broad, or clipped is the same failure it was meant to replace

**Evidence.** Unit A4 was blocked on four P1s (review of commit 5110451): `action_interrupt` at `talaria/ui/app.py:1556` sent `session.interrupt` with an empty session id when no turn was in flight and left the notice empty; `StatusRegion.on_click` at `talaria/ui/status_region.py:64` advertised “click status” while `compose` yielded only an empty marker and `status_tick` at `talaria/ui/app.py` returns early when `status_runner is None` — with no status command the region is one blank row; `TranscriptPane.on_click` at `talaria/ui/transcript.py:1742` re-followed on any click anywhere while reading scrollback; `HelpBar` at `talaria/ui/app.py:823` rendered 164 and 126 characters into one 80-column row with `text-wrap: nowrap` and `ellipsis`, so at 80×24 the live footer ended at `end/F5 follow (click bo…` and the replay footer clipped the macOS note. The three P2s were a swallowed `except Exception: pass` in the status click handler, five tautological assertions (`tests/ui/test_a4_function_key_row.py:97,108,294,302,377`), and a prompt-region claim that 75% keeps both deny-all hints visible when the reviewer measured 14 rows and only the first hint visible without scrolling.

**Mechanism.** The eaten-key identity (no bytes, indistinguishable from not pressed) motivated redundant paths, but a redundant path that nothing renders, that is the entire pane, or that is clipped off-screen fails the same charter E2 the eaten key does — a signal whose failure is indistinguishable from success. `ctrl+c` reclaiming Textual 8.2.8's system `help_quit` binding makes the idle guard load-bearing: without `state.turn == "streaming"` the universal “get me out” reflex fires a destructive operation with no feedback. The help footer's backing `help_text` property still held the full string while the screen showed ellipsis, so the sixth acceptance item's test passed on the property and missed the clipping. The status region's disabled marker lives in `runner.tick()` at `talaria/status/runner.py`, but `talaria/cli.py` returns no runner when no command is configured, so `status: no command configured` is never produced in the default operator experience.

**Generalizable rule.** A redundant path must be visible at the size the operator actually uses, scoped to the mode that owns it, and asserted against what renders rather than the backing property — and a destructive chord that reclaims a system binding needs an explicit “nothing in flight” guard with visible feedback. When fitting 80 columns, cut entries rather than let them clip: four paths that show beat nine that show three with ellipsis.

### A stub for a collaborator that does not exist yet gets keyed to the nearest thing with a similar name

**Evidence.** Unit C1 shipped the composer's key seam with a predicate meaning "is the slash palette
open". Unit C2, which owns that palette, is not implemented. The predicate was written as
`self.app.palette` with a `.showing` boolean — which resolves, but to `PaletteRegion`
(`talaria/ui/palette.py`), the read-only foldable command listing bound to a function key. That region
takes no focus and claims none of the five keys the seam is about. With it open the composer still held
the caret, so pressing Enter took the seam branch and Textual's `TextArea` inserted a newline: the
message was never sent, with no notice and no refusal. Four continuous-integration checks went red on
`tests/transport/test_commands.py::test_the_client_local_entry_is_listed_unsupported_and_never_dispatched`,
and an independent code review found the same defect separately with a driven probe. The repair
(`talaria/ui/composer.py`, `_is_slash_palette_open`) returns `False` today and says in its own docstring
that it is *not* keyed to the command listing.

**Mechanism.** Two mistakes compounded, and each is invisible alone. The first is naming: an attribute
called `palette` existed, so the predicate found something to bind to and type-checked, lint-checked and
imported cleanly — the extension point looked honest because nothing about it was unresolved. The second
is the destination: the seam's true branch read `await super()._on_key(event)`, which the author
intended as "let this key go to whoever claimed it". The superclass there is the text editor, so the
branch actually meant "give this key to the text editor". Both mistakes are silent at every gate that
runs before a key is pressed.

**Generalizable rule.** A stub standing in for an unbuilt collaborator must resolve to *nothing*, not to
the nearest existing object with a matching name — a predicate that returns a constant and says why is
an honest extension point; one bound to a real object is a live behaviour change wearing a stub's
comment. And `super()` is not a forwarding address: delegating to the superclass is correct only for
keys nobody has claimed. When a region claims a key, act on it there or post a message that region
consumes.

### A stash that survives arrowing is one value taken once, not a ring

**Evidence.** Implementing up-arrow history for the composer (`talaria/domain/composer_history.py`, `talaria/ui/composer.py:116`, `talaria/ui/app.py:2789`) against the unit C1 plan. Three cross-unit questions were settled by root ruling before code was written: both units claim keys in `ChatTextArea._on_key` (not in `TalariaApp.on_key`), `Down` when the palette is closed belongs to history under the same caret-boundary predicate as `Up`, and the palette opens only on typed input, never on programmatic writes to `composer.text`. The implementation that made the first two green — moving `Down` from the app to the widget and capturing the draft on the first `Up` from the sentinel — failed the third until the history recall wrote `composer.text` directly and the palette's open predicate was checked before either unit's handler ran at the same site. `grep -rn "_on_key" talaria/` showing a single site was added as the review gate.

**Mechanism.** History is one frozen value (`entries`, `draft_stash`, `index`) with pure transitions `push`, `move_up`, `move_down`, `abandon` in `talaria/domain/composer_history.py`; the widget computes the caret boundary from `cursor_location` and passes the boolean in, so the domain never imports the terminal framework and `tests/domain/test_boundary.py` stays green. The stash is taken once on leaving the sentinel and is thereafter read-only until the sentinel is re-reached or a submission clears it; moves inside history and edits to a recalled entry never overwrite it, which is what keeps a half-written message from being replaced by a typo after two `Up` presses. The in-memory, capped (100, `MAX_HISTORY`) store keeps operator text off disk entirely, satisfying the public-repository privacy constraint for v0.3 without a file, mode, or path to audit.

**Generalizable rule.** A second `Up` handler is not a style preference — it is a review failure. When two features share a key surface, the predicate is one ordered site evaluated before either handler, and a test that drives `Up` must assert entry, index, and stash, not just that the composer text changed — a wrong entry still changes the text.
### A repair that reports success can leave a fresh defect in the thing it repaired

**Evidence.** The unit C2 planning document went back for repair against a review that found two
blocking findings, five fabricated quotations and fifteen wrong citations. The repairing session
returned a report saying every finding was repaired and none declined. Fifteen citations really were
fixed — five re-checked by hand were exact. But the repair introduced a contradiction into the very
acceptance item it was correcting: the item now asserts that typing a space and then `/a` **opens** the
palette, because leading whitespace is stripped, and in the same sentence that typing `/` with the
caret off column zero leaves it **closed**. For a line holding one space and a slash, both clauses
apply and they disagree. Repaired by the root session as `3b0af98`.

The review's original finding was that this same acceptance item contradicted the decision defining the
predicate. The repair fixed the direction the review named and left a contradicting clause standing in
the same sentence.

**Mechanism.** The clause was written against an earlier design where the predicate tested the caret
column. The adopted design tests the stripped text of the whole line and has no notion of caret column
at all, so the clause could not have been satisfied by any implementation of the mechanism the plan
adopts. A repair pass reads for the finding it was given; it does not necessarily re-read the sentence
it is editing against the mechanism section three headings away.

This is the second instance in this release. An earlier repair of the unit B2 plan introduced three
errors of its own, all found only because the plan was re-verified after repair rather than accepted on
the repairing session's report.

**Generalizable rule.** Re-verify a repair against the artifact, never against the repair report — and
re-read the *whole* sentence a finding touches, not the clause the finding named. Two of this release's
repairs introduced fresh defects, and both reports said the work was complete.

### A status-check poll that tests `conclusion` reports success before the checks have run

**Evidence.** A background poll on a pull request's checks used the jq expression
`.conclusion // "PENDING"`, intending to treat a check with no conclusion as still running. It reported
"checks concluded: SUCCESS,,,SUCCESS,SUCCESS,," on its first pass, while GitHub's own merge state for
that pull request read `BLOCKED` and four of the seven checks were `IN_PROGRESS`.

**Mechanism.** `gh` reports a running check's conclusion as an empty string, not as `null`. jq's `//`
operator substitutes only when the left side is `null` or `false`, so `""` passes straight through and
the `"PENDING"` branch never fires. Every entry then looked like a concluded check, and the loop exited
on its first iteration. The failure is silent and shaped exactly like a pass.

**Generalizable rule.** Build a check-rollup predicate on `status == "COMPLETED"` and never on any test
of `conclusion`; require the rollup to hold all seven of this repository's checks before reading it at
all. Both halves matter — an empty rollup and a running rollup fail toward "looks fine", which is the
direction that ships.

### Seven passing cases cannot tell a live guard from a dead one

**Evidence.** Reviewing a repair to `tests/replay/test_gate.py`, the root session claimed that the
replay gate's middle failure branch — `elif not content_is_complete(app.state, final_view)` at
`talaria/replay/gate.py:1380`, where `final_view` is `transcript_view(app.state)` built six lines
earlier — was dead code that could never fire, and instructed a child session to file it as a defect.
The claim rested on `content_is_complete`'s own docstring, which warns that
`view == transcript_view(state)` "would pass no matter what", plus an empirical check: the call
evaluated `True` across seven hand-built states including empty text, duplicate entries, mixed kinds
and in-flight streaming text.

The claim was wrong and was withdrawn before the filing landed. `content_is_complete` renders each
entry **in isolation** — `transcript_view(SessionState(transcript=(entry,)))` at `gate.py:1041` — and
then requires those lines to appear in order in the aggregate view. Mutating the aggregate projection
to drop its last entry while leaving per-entry rendering correct returned `False`. The branch guards a
real class of bug.

**Mechanism, and why the evidence looked strong.** Every one of the seven cases ran *correct* code.
A guard that is live and a guard that is dead behave identically when nothing is broken — both stay
quiet. Volume of passing cases feels like evidence and is not: seventy would have been no better than
seven. The only observation that separates the two is breaking the thing being guarded, and that
observation was one mutation away throughout.

The docstring compounded it. It warns against `view == transcript_view(state)` — an *equality*
comparison — which is not what the function does internally. Reading the warning as applying to any
call whose `view` argument is `transcript_view(state)` is a plausible over-read, and the surrounding
code invites it: `interface_shows_everything`'s docstring at `gate.py:997-1005` says the call sites
*were* effectively self-comparisons and that blanking the pane "produced a completely blank screen and
a `pass` verdict with zero content loss." Both things are true at once — the branch cannot see the
pane, and it can see an aggregate projection loss — and collapsing them into "dead code" loses the
distinction that matters.

**Generalizable rule.** To claim a check never fires, make it fire. A guard's liveness is only
observable by breaking what it guards, so mutation is not the strongest evidence available — it is the
*only* evidence, and passing cases are not weak evidence of deadness but zero evidence. The same
session had already demanded exactly this of three child reviewers before failing to apply it to its
own finding, which is the more useful half of the lesson: a verification standard held for others and
not for oneself is not a standard.

### A mutation proves an assertion has teeth, and says nothing about whether it will pass tomorrow

**Evidence.** The replay-gate reachability flake was declared fixed and its queue entry closed. Hours
later the same assertion, `assert measurement.content_loss_failures == 0` in
`tests/replay/test_gate.py::test_reachability_coverage_rides_the_poll_not_the_checkpoint_schedule`,
failed `python-check-linux (3.13)` on a pull request whose entire diff is two files under `docs/`. The
diff that had "fixed" it turned out to be a removed comment and an added comment: no behavioural
change to that test at all. Instrumenting all five `failures += 1` sites in `talaria/replay/gate.py`
and sweeping the first arm's grace window shows every failure arriving from the mid-stream reachability
branch at `:1268` and none from any settled branch — 46 failures at 0.02 s, none at 0.05 s and above
on an unloaded machine, against the 0.2 s the test uses.

**Mechanism.** The repair was accepted on a mutation: `interface_shows_everything` was made to return
`False`, the assertion went red, and that was read as confirming the repair. The mutation was sound and
its conclusion was true — the assertion does have teeth. It was simply an answer to a different
question than the one being asked. Closing a flake is a claim that an assertion *passes when nothing is
broken*; a mutation only shows it *fails when something is*. Those are independent properties, and a
flaky assertion with teeth satisfies the second while failing the first. The error compounded because
`content_loss_failures` is a counter fed from five separate sites: mutating the branch that came to mind
said nothing about the four that did not, and the flake lived in one of those. The closing note then
wrote the false half down — "the settle is deterministic" — which is true of the settled check and
irrelevant to a counter that also counts a wall-clock-gated mid-stream check.

**Generalizable rule.** Match the evidence to the claim: mutation answers "would this notice a bug?",
repetition under load answers "will this pass when there is none", and neither substitutes for the
other. Before closing a flake, require a diff that changes behaviour — if the only change is a comment
explaining why the test is now fine, nothing has been fixed. And when the assertion under repair reads
a counter rather than a condition, find every site that increments it and mutate the one the observed
failure actually came from, not the one the repair happens to be about.

## 2026-08-11

### Two tests in this suite decide correctness by elapsed time, and both went red on documentation

**Evidence.** Two Linux continuous-integration failures on 2026-08-11, on two different pull requests, neither of which could have caused them. `test_the_projection_and_the_domain_transcript_agree_at_every_pause_point` (`tests/ui/test_transcript_bounds.py:313`) failed `assert 2 >= 3` on pull request 61, whose entire diff is three files under `docs/`. `test_reachability_coverage_rides_the_poll_not_the_checkpoint_schedule` (`tests/replay/test_gate.py:1381`) failed `assert 1 == 0` on pull request 64, whose change provably never executes under the replay gate — the gate builds `TalariaApp` at `gate.py:1217`, `:1433` and `:1454` with no startup selection, so `begin_live_startup` short-circuits and neither `open_session` nor `_land_session` runs. Both passed the same Python version on a different runner, and both pass locally on the branches that "broke" them. Both were confirmed by a clean re-run of only the failed job.

**Mechanism.** Each test asks a real question and then answers a timing question instead. The first wants "is the invariant true at several points during a replay", and enforces it as "did I get at least three samples before the replay drained" — which measures how the runner scheduled `pilot.pause()` against the replay source. The second wants "does a correct pane record zero content loss", and separates correct from broken by whether the pane caught up inside a 200 ms grace window — which measures runner load. Neither dependence is hidden: the gate test's own comment says the window was chosen "comfortably above the pane's 50 ms coalescing flush so a correct, legitimately-lagging pane cannot fail the first arm (the run-9 lesson)". It already failed this way once and the response was to widen the margin, which postpones the failure rather than removing it. That is why a second instance was predictable and why the third will be too.

**Generalizable rule.** A wall-clock margin is not a test boundary, it is a bet on the slowest machine that will ever run the suite — and widening it after a failure renews the bet at longer odds instead of settling it. Where a test needs time to pass, make the clock an input the test controls: drive the sampler in explicit ticks, or size the workload so the count the test needs is a property of the data rather than of the schedule. Until that is done, treat any red job on a documentation-only diff as a claim to disprove with a re-run before it is treated as a regression — and file the flake, because the real cost is not the wasted re-run, it is that a suite which cries wolf trains everyone to merge past red.

### A wait that returns instantly reads exactly like work that finished instantly

**Evidence.** The v0.3 release runs its units in child sessions hosted by the operator's terminal multiplexer, and the root session waits on them with that tool's own "wait until this agent settles" call. On two child sessions launched on the Claude command-line interface pointed at a third-party endpoint, the wait returned in under a second with a success status and an agent state of `idle` — while both sessions were demonstrably mid-turn, their rendered panes showing a working spinner, their token counts climbing past 38,000, and their internal revision counters at 68 and 41. The multiplexer's own `state_change_seq` for both was frozen at the value it held at launch. The same launch path also returns `agent_prompt_stalled` on a prompt that in fact landed and was being worked on.

**Mechanism.** Lifecycle detection is inference from what a pane renders, and it is calibrated per agent kind. A session started through a route the detector does not recognize never produces an observed transition, so its status stays pinned at whatever it was when the pane was first classified — which is `idle`, because a freshly started agent genuinely is idle. The wait call is then correct on its own terms: it waits for the first settled state and finds one immediately. Both halves fail in the direction that looks like success. A wait that returns instantly is indistinguishable, at the call site, from work that completed instantly; and because the *launch* succeeded and the *prompt* succeeded, nothing upstream suggests the detector is blind. The compounding cost is that the orchestrator's entire unattended loop hangs off that wait, so a silently no-op wake-up mechanism does not present as a broken tool — it presents as an orchestrator that keeps stopping and handing control back for no stated reason.

**Generalizable rule.** Never let a completion signal be the same shape as its own failure. Where a wait can return without having waited, prove liveness independently before trusting it: check that a monotonic counter actually moved between two reads, or poll the rendered surface for stillness, rather than reading a status field the detector may never update. The polling detector is engine-agnostic and worth preferring outright — it works for agent kinds the multiplexer does not recognize at all, which the status-based one cannot. Correspondingly, treat a stall or timeout error as a claim to verify rather than a fact: read the surface before resending, because a resend on a false stall double-prompts a session that is already working.

### A local branch can be dozens of commits ahead of its remote and hold the only copy of published evidence

**Evidence.** `feat/v0-2-block-markdown-build`, deleted 2026-08-11 during branch cleanup. Its remote tip was `5fd0dea`; its **local** tip was `179a16a`, **39 commits ahead and never pushed**. Those 39 commits included `67589a9`, `4498bec` and `2e96324` — the three confirming runs that [the block-markdown gate results](../analysis/2026-08-09-block-markdown-gate-results.md) cite by hash, in a document the v0.2.0 release notes link to as the record behind the 24-of-24 verdict. None of the three is reachable from `main`, because that work reached `main` through pull request 49 as a different set of commits. A `git branch -D` would have destroyed all three with no remote copy anywhere. Preserved instead as the annotated tag `evidence/block-markdown-gate`, pushed and verified to resolve on GitHub before the branch was deleted.

**Mechanism.** Two ordinary facts compose into a trap. First, a branch's local and remote refs are independent, and nothing in `git branch -a` output distinguishes "this local branch is pushed" from "this local branch is 39 commits ahead" — both print as one line. Second, the standard safety check for deletion asks the wrong question: `git merge-base --is-ancestor <branch> main` answers "has this content landed", and the answer was correctly "no", but the natural reading of a *stale-looking* branch is that the work landed by another route and the branch is residue. That reading was right about the code — `main` holds roughly 9,500 lines the branch never got — and wrong about the history, because a gate document cites *commits*, not content. Content can be superseded while its provenance stays load-bearing.

**Generalizable rule.** Before deleting any branch, check two things the merge-status question does not cover: whether the local ref is ahead of its remote (`git rev-list --count origin/<b>..<b>`), and whether any committed document cites a commit only that branch can reach (`git log --oneline main..<b>` against a grep of the docs tree). Where published evidence names a commit by hash, that hash is part of the deliverable — preserve it with a tag before the branch goes, and verify the tag resolves on the remote rather than assuming the push carried it.

### A release published by hand and a release published by the tag are the same release, and the hand-made one wins by losing

**Evidence.** The v0.2.0 release, cut 2026-08-11. The tag was pushed and the release was then created by hand with `gh release create` roughly a minute later. `.github/workflows/release.yml`, triggered by the same tag push, ran steps 1 through 15 green — tag-versus-package-version agreement, ruff, mypy, pytest, bandit, the gate block reading READY, the distributions built, and the built artifact installed clean into a fresh environment and reporting its version — then failed at step 16 with `a release with the same tag name already exists: v0.2.0`. Net effect: `v0.1.0` carries `talaria-0.1.0-py3-none-any.whl` and `talaria-0.1.0.tar.gz`; **`v0.2.0` carries no assets at all.**

**Mechanism.** The workflow's create step is not merely the last step, it is the *delivery* step — the only place the artifacts built and verified in steps 14 and 15 become reachable by anyone. Doing it by hand first does not duplicate that work, it discards it, and it discards it in the one failure shape that looks harmless: a red run whose every substantive check is green, failing on a name collision. Reading the run's conclusion alone says "the release failed"; reading its steps says "the release was fully validated and then not delivered". Neither reading is available from the release page, which shows a normal-looking release with the correct notes.

**Generalizable rule.** When a pipeline both validates and publishes, the publish step is load-bearing evidence, not a formality — never race it by hand, and after any release check the *assets*, not just the release. In this repository: push the tag and let `release.yml` do the rest. Where a hand-published release already exists, the provenance-preserving repair is to delete the release (never the tag) and re-run the failed workflow run, so the attached artifacts are the ones continuous integration built from the tagged tree.

### A check that runs but is not required is a check that has already stopped checking

**Evidence.** Branch protection on `main` requires exactly `python-check (3.12)` and `python-check (3.13)`. The Validate workflow's Node job, `check` (`npm run typecheck && npm test && npm run format:check`), is not in that set. It began failing on a Prettier violation in ADR-0006 introduced during the block-markdown build, and merged red twice — with the block-markdown work (`05ecaa6`) and again with the v0.2.0 release merge (`d925891`) — before anyone noticed. Fixed in `5211a8c`; `main` green again at `06dc858`.

**Mechanism.** A non-required job still runs, still reports, and still shows a red mark next to a pull request — so it produces exactly the signal a person would notice *if they were looking at the run rather than at the merge button*. The merge button stays green, and the merge button is what gets looked at. The gap is silent by construction: nothing distinguishes "this job passes" from "this job cannot stop anything", and the difference only surfaces as a commit history where the failure is already two merges old.

**Generalizable rule.** For every job in a validation workflow, decide explicitly whether it is required, and treat "runs but is not required" as a state that needs a written reason rather than a default. The audit is one call — `gh api repos/<owner>/<repo>/branches/main/protection` — and it belongs in the release checklist, because a release is exactly when the discrepancy costs the most.

### Notes written for fidelity carry the operational detail a public repository forbids

**Evidence.** `docs/analysis/2026-08-10-v0-2-hands-on-notes.md`, written to capture a live hands-on session in the operator's own words and merged on 2026-08-10, named the operator's Hermes profile in five places — including the full command line the gateway runs under. Requirement R12 is explicit: no profile name, profile path, or other operator-specific inventory from `GET /api/profiles` in a committed fixture, document, or commit message, because this repository is public. Redacted 2026-08-11; `git grep` for the name now returns nothing across the tracked tree.

**Mechanism.** The two goals pull in opposite directions and only one of them announces itself. Fidelity is the stated purpose of a notes document — quote verbatim, name the exact command, record what was actually configured — and every one of those instincts produces operator-specific inventory. The redaction rule, meanwhile, is written for *fixtures and inventory dumps*, where the leak is obvious; it reads as inapplicable to prose. Root-causing a live configuration problem in writing is precisely where the two collide, because the root cause **is** the operator's configuration.

**Generalizable rule.** Any document that narrates a live session against real infrastructure gets a redaction pass before it is committed, separate from the review of whether it is correct — correctness review does not catch this, because the leaked detail is exactly the detail that makes the account true. The mechanical check is one command per known-sensitive term (`git grep -n <term>`), run against the tracked tree rather than the file being edited.

## 2026-08-10

### Two hours in a real terminal found seven defects that 24-of-24, six review rounds and 1,700 tests could not

**Evidence.** The first hands-on drive of v0.2 on a real desktop, against a live gateway, immediately after the release merged: [docs/analysis/2026-08-10-v0-2-hands-on-notes.md](../analysis/2026-08-10-v0-2-hands-on-notes.md). Nineteen operator notes produced seven defects and four design questions. The two worst were invisible to every existing check. The approval card has no keyboard path on macOS at all — cards never auto-focus unless input-backed (`talaria/ui/prompts.py:1171`) and are reachable only through the `F1` jump, and `F1` never arrives because the desktop claims it; both keys the card advertises (`enter select · esc decline`) were tested and neither works. Mouse selection lands several rows above the click. Neither involves a wrong value, a dropped row or a missed deadline, so neither is expressible as a gate check.

**Mechanism.** The gate's checks are all statements about the process's own state — rendered rows against projected lines, mounted widget counts, apply latency, RSS. Every defect found today is a statement about the *boundary* between that process and a human at a desk: which keystrokes the window manager delivers, where a click lands, whether a printed sentence means to a reader what it means to its author. Both v0.1 and v0.2 record "no run on either platform has used a real terminal emulator" as a known limitation, and the release was shipped with that limitation accepted — correctly, since it was named. What was not appreciated is that the limitation is not a *coverage gap of the same kind* as the others, to be closed later by more of the same instrument. It is a different class of claim: no pseudo-terminal has a window manager to intercept a key, and no assertion can tell you a status row reads as gibberish to the person it was written for. Confirmation came from within the run too — the same session falsified two of its own conclusions within minutes (a "macOS eats function keys" generalisation killed by `F8` and `F9` working, and a `platforms.changed` flood confirmed as faithful rendering only after the frame log showed 26 events on the wire).

**Generalizable rule.** A verification apparatus certifies the seam it is defined over and says nothing about the seam outside it — and the more thorough it is, the more it reads as a statement about the whole product. When a known limitation names a whole class of claim the instrument cannot make (real input devices, real displays, real readers), treat it as a required second method with its own schedule, not as coverage to be extended later. Ship a release only after someone has driven it; budget the hours before the tag, not after.

**Corollary, from the same run.** A design that surfaces unknown inputs rather than dropping them (`talaria/domain/decode.py:114`, unknown gateway event types drawn as named rows) is right, and its failure mode is only visible against a live peer: one ordinary turn carried 26 `platforms.changed` events, each drawn as a red row, while 204 `sessions.changed` events passed in silence purely because that type happened to be in the known set. Every gap in such a set is a flood waiting for a real peer to find it, so the set needs a live capture on a schedule — which is exactly what `_OBSERVED_ON_A_LIVE_GATEWAY` (`decode.py:110`) says in its own comment.

## 2026-08-09

### The same text, two row conventions: a seam between them needs a count check, not a text check

**Evidence.** The CR2 re-review fix commit on `feat/v0-2-block-markdown-build`: the commit handoff adopted a line-kind tail widget-for-widget on `record.raw_body == tail.applied_text` alone. A body ending in a newline has one more committed row (`split("\n")` — the span convention) than tail rows (`splitlines()` — the projection's tail convention), so adoption mounted a one-row-short unit under the entry's two-row span and `rendered_lines == view.lines` broke — probed live (`('',)` against `('', '')`) while every existing test passed. Pinned by `tests/ui/test_transcript_blocks.py::test_a_committed_trailing_newline_body_never_adopts_a_short_line_tail`. CR1 finding 4 was the same convention split at the weld/fold seam.

**Mechanism.** Text equality across a seam between two splitting conventions is not row equality. The conventions diverge twice: a trailing newline is one extra `split("\n")` row (count differs), and a `\r\n` or bare `\r` is one `splitlines()` boundary but stays *inside* a `split("\n")` row (counts equal, row content differs — Codex's `" \r\n "` probe adopted `(" ", " ")` under a view of `(" \r", " ")`). The guard therefore compares the **complete projected row sequences** — `_welded_tail_lines` (splitlines) against `_welded_entry_lines` (split, the convention the span and the rendered identity are stated over) — never just counts. Two wrong cuts preceded it: `len(tail.lines)` (the *retained* widget count, which a capped monster tail can never satisfy, so every capped adoption was rejected and the full body remounted fresh at commit — the exact transient the cap exists to prevent), then a complete-count comparison (which the `\r` shape slips through). Pinned by `test_a_capped_monster_tail_is_still_adopted_at_commit` and `test_a_carriage_return_body_never_adopts_the_tails_row_content`.

**Generalizable rule.** When an artifact is handed across a seam between two conventions, guard the handoff by comparing the downstream convention's own complete output against what will actually be shown — not a proxy for it. Counts are a proxy; retained windows are a proxy; only the full sequences say the two sides agree.

**The remedy is a rewrite, not a rejection.** The third confirm round showed why "reject and rebuild" is the wrong arm of the guard: a divergent capped monster fell through to an uncapped fresh build while the old tail was still mounted — 1,203 new widgets beside 501 existing, a 1,704-widget transient no settled metric sees (`peak_mounted` samples after condensation). Both sides of the seam hold *the newest rows of the same text*, so the correct move is a positional in-place retarget (`_retarget_line_unit`): reuse every mounted widget, rewrite sources to the committed rows, mount only the rare extra row. Zero fresh mounts on the monster shapes; pinned by `test_a_divergent_capped_monster_commits_without_a_mount_transient` with a mount spy, because only an instrument at the mount seam can see a transient the settled checks cannot.

### A reset check keyed on mounted state has a hole exactly where eviction is most aggressive

**Evidence.** CR1 confirm round (Codex re-review, 2026-08-09, evidence cited by sha256 `3749408165adbe75…` in the git-ignored saga dir): a live probe drove a monster fallback tail that folded every committed entry (`_top=1`, `_tail_top=596`, `_entries` empty), then switched sessions — the new session came up with `condensed_count=1` and `rendered_lines=()`, its first row treated as already folded. Fixed in `talaria/ui/transcript.py` (`_reset_if_history_changed` + the `_last_entry_id` watermark), pinned by `tests/ui/test_transcript_blocks.py::test_a_session_switch_after_a_monster_tail_folded_everything_still_resets`, which fails on the pre-fix code at the mount assertion.

**Mechanism.** The session-switch reset detected a swapped history by looking for a *mounted* entry id absent from the new records — but folding is precisely the process that empties the mounted set, so the check went blind in the one state where the pane carried the most cross-session residue (a stale `_top` describing the outgoing session's line arithmetic, under which the new session's line spans, restarting at zero, all read as folded). The fix keeps a one-integer lineage watermark — the newest entry id of the last accepted records set — which survives folding and is lineage-sound by two invariants `land_session` documents: entries are never deleted within a lineage, and `entry_seq` climbs across a session clear rather than restarting, so a swapped-in history can never contain the outgoing lineage's newest id.

**Generalizable rule.** State that summarizes evicted content (a fold counter, a condensed prefix) must be guarded by an identity that survives the eviction; a guard that reads only what is still present goes blind at maximum eviction, which is exactly when the summarized state is largest and stalest.

### The "escape valve" was the hot path: a fallback branch treated as rare carried quadratic growth and no bound at all

**Evidence.** The first full-scale replay gate run (stress corpus `talaria-stress-v1-50000d-seed20260802`, 2026-08-09) failed `workload_latency_growing-open-fence` at p99 **17,697 ms** against KTD1(d)'s 50 ms ceiling, with `peak_descendants` **10,002** for a single live tail. After the fix pair — incremental append in the fallback growth path plus the tail mount-cap — the same workload's steady-state applies measure ~35 ms with mounted tail widgets bounded by `mount_cap`. Commits: the incremental-growth fix, the RA4 measurement amendment, and the tail-cap change on `feat/v0-2-block-markdown-build`.

**Mechanism.** Three findings stacked. First, `_reconcile_tail`'s fallback growth branch dropped and rebuilt every line widget on every delta, with a comment declaring the path "the degenerate-content escape valve, not the common case" — but a model streaming a long fenced code block is the single most common heavy event this product renders, and it lives exactly on that path, so the escape valve *was* the hot path: O(total lines) per delta, quadratic over a stream. Second, the plan's ceiling sentence — "the tails, each bounded by the two-condition trigger" — read as though demotion capped the tail; demotion only *switches the rendering*, after which nothing bounded the widget count at all. Third, the quantile's tolerance was an illusion: nearest-rank p99 over ~90 post-warmup samples is arithmetically the **maximum**, so the ceiling as stated demanded the one-time block-to-lines demotion apply finish under 50 ms, which mounting a capped widget run cannot do (RA4 now excludes that one flagged boundary and reports it verbatim).

**Generalizable rule.** When a "rare-case" branch is reachable from streaming input, benchmark it as the hot path — the comment saying it is rare is a hypothesis, not a measurement. And before making a quantile a ceiling, compute what it actually selects at your sample size: p99 of 90 samples is the max, and a ceiling that is secretly a max forbids every one-time cost you meant to tolerate.

### A mid-stream invariant checker must know when the mutator is mid-flight

**Evidence.** The same gate run failed `content_loss` with 2 of 11 stress checkpoints reporting "projected line 0 … owned by no block" — on a plain paragraph line that is always owned. The count fluctuated across identical replays (1–3), and the settled checkpoint always passed. Textual's `Markdown.update` sets a document's `source` synchronously and then *awaits* the child remount; `document_ownership` checks `source == applied_text` first, and that passed at the failure instant — the widget's text was current while its children were stale.

**Mechanism.** The ownership proof was documented as "a true invariant at every instant", but the invariant spans an await boundary inside the mutator: between `source` assignment and child remount, "blocks cover the text" is legitimately, transiently false, and a concurrent sampler task landing in that window reports scheduling as corruption. The fix publishes the mutator's own state — `TranscriptPane.apply` counts itself in flight — and the sampler yields until quiescence (bounded) before proving ownership, while the settled checkpoint independently asserts the marker cleared, so a stuck marker fails loudly instead of silently excusing every mid-stream sample.

**Generalizable rule.** "Invariant at every instant" is only true of code with no awaits inside the mutation; if the mutator suspends, the checker needs an in-flight signal from the mutator itself, plus a settled assertion that the signal cleared — the second half is what keeps the signal from becoming a hole.

### A session has two ids and only the durable one survives the process — and "most recent" belongs to whoever spawned last

**Evidence.** The U8 live acceptance run,
[docs/plans/2026-08-09-u8-live-acceptance-results.md](../plans/2026-08-09-u8-live-acceptance-results.md)
observations 1 and 2, recordings `a1583ff3…` and `3934ee30…` (sha256-cited there). Resuming by the
runtime id the `session.create` reply returned (`07e299c5`) was refused with gateway code 4007;
the durable `stored_session_id` (`20260809_084412_b08629`) resumed correctly. Separately,
`--resume` attached to a session a background webhook automation had spawned seconds earlier,
because `session.most_recent` answers for the whole gateway, not for the operator's own activity.

**Mechanism.** The gateway issues a fresh runtime id per attachment and keys durable storage by
`stored_session_id`; the runtime id dies with the process that held it. `session.most_recent` is
global: any spawner — webhook, cron, another client — moves it. The v0.2 `/sessions` picker
already respects this split (it lists, highlights, and resumes by durable id — verified in leg 7).

**Generalizable rule.** Address sessions by durable id everywhere a session outlives a process,
and treat "most recent" as nondeterministic on any machine where automations spawn sessions —
scripted drives must capture the durable id at create time and resume by it explicitly.

### A race you can reason about but cannot lose on demand still needs a test that fails — drive the sequence instead of hoping to lose the schedule

**Author.** unit U6 of the v0.2 plan, adding KTD2's landing barrier to
`talaria/ui/app.py:_land_session`

**Evidence.** The window is real and structural: `LiveSource._ingest` resolves the RPC future
(`talaria/transport/source.py:589`) and then enqueues the frame record (`:601`), while the app's
frame pump (`talaria/ui/app.py:_pump`) drains that queue in a separate task. An event the gateway
sent immediately after a `session.resume` reply can therefore reach `apply_frame` before the
coroutine awaiting the reply has seeded the history that event follows. The plan asked for a
"reply-then-event back-to-back transport test" to pin it. That test was written — the stub gateway
gained a `follow_ups` hook that writes the reply and the next event with no await between them
(`tests/transport/conftest.py`) — and **it passes with the barrier removed**, measured across five
runs. Instrumenting `ingest` showed why: with both processes on one event loop, only the JSON-RPC
reply frame arrives inside the landing window; the event is read off the socket a loop turn later,
after `_land_session` has already run.

**Mechanism.** How many await layers sit between the resolved future and the seeding coroutine
decides who wins, and here there are two (`asyncio.wait_for(asyncio.shield(future), timeout)`) —
enough for the awaiting side to be scheduled before the frame that would beat it has even been
read. The schedule is an accident of the harness, not a property of the code, so a test that hopes
to lose the race asserts nothing on every run where it wins. The fix was to keep the end-to-end test
for what it *can* prove (the outcome is right, and the barrier is engaged — it asserts inbound
frames were actually held) and add a second test that holds the landing open with `app._landing()`,
delivers the frame inside it, and seeds — the same sequence with the timing taken out. That one
fails without the barrier, and the failure is the exact defect: the reducer adopts the event's
session id, and the resumed history is appended *below* a line from the turn that came after it.

**Generalizable rule.** Before trusting a concurrency test, delete the thing it tests and watch it
fail. If it still passes, it is pinning an outcome, not a mechanism — keep it, label it as such, and
write a second test that drives the interleaving directly.

### A fixture that cannot exist on the wire hides the feature it was supposed to cover

**Author.** unit U6 of the v0.2 plan, repairing `RESUMED` in
`tests/transport/test_session_startup.py`

**Evidence.** The `session.resume` stub fixture read `"message_count": 3` with `"messages": []`.
No gateway sends that: an empty array is the *omission* shape and it arrives with
`"messages_omitted": true` (`tui_gateway/methods_session.py:494-500`). Because every startup test in
the suite ran against that fixture, no test in the repository had ever seen a resumed message, and
`--resume` shipped rendering an empty transcript with nothing red anywhere.

**Mechanism.** The fixture was internally inconsistent in a direction that made the untested path
*look* covered: the count said there was history, the array said there was nothing to render, and
assertions written against "the session was focused" passed either way. An impossible fixture does
not fail — it silently narrows what the suite can observe.

**Generalizable rule.** Check a fixture against the code that *produces* it, not only against the
code that consumes it. A reply shape no server can emit is a coverage hole wearing a test's clothes.

### mypy narrows a variadic tuple to `tuple[()]` after an emptiness assert, and the next comprehension over it stops type-checking

**Author.** unit U6 of the v0.2 plan

**Evidence.** In one test, `assert app.state.transcript == ()` (and equally `assert
len(...) == 0`) narrowed `tuple[TranscriptEntry, ...]` to `tuple[()]`; a later comprehension over
the same expression then failed with `Need type annotation for "entry" [var-annotated]`, pointing at
a line that had nothing wrong with it. `reveal_type` was what found it.

**Mechanism.** Tuple-length narrowing is sound for the assert and wrong for everything after it,
because the attribute is re-read and mypy keeps the narrowed type for the member expression.

**Generalizable rule.** Assert emptiness through a value you have already extracted
(`rows = [e.text for e in x]; assert rows == []`), not against the tuple attribute itself.


### A per-session counter and a retained per-session tombstone set are safe apart and unsafe together, and the switcher is what puts them together

**Author.** unit U5 of the v0.2 plan, hardening `talaria/domain/state.py:focus_session` before the
`/sessions` switcher makes it reachable

**Evidence.** Approval prompts carry no request id on the wire, so Talaria synthesizes one:
`approval:<session>#<n>`, numbered by `SessionState.approvals_seen` (`state.py`,
`_on_prompt_request`). `focus_session` reset that counter to zero on every switch and cleared
`flushed_prompt_ids`, the set of prompt ids Talaria has already told the operator are gone. U5 had
to keep the tombstone set across a switch — dropping it is what lets a late `restore_prompt` put a
closed control back on screen, and the gateway never emits a second expiry to close it again. With
the set retained and the counter still restarting, switching away from a session and back to it
mints `approval:<that session>#1` a second time, the retained tombstone from the first visit matches
it, and the returning session's first approval is swallowed as an already-closed prompt: no card,
for a command the gateway is still holding.

**Mechanism.** Session-qualifying the key looks like the whole fix and is not. Qualification
separates *concurrent* sessions; it does nothing about the same session being focused twice, which
is exactly what a switcher introduces and what a reconnect-only caller never did. The uniqueness
property the retained set actually needs is uniqueness over the lifetime of the retention, not over
the set of session names. A counter that only ever climbs supplies that; qualification then just
makes the key legible in a log. The fix is one line — stop resetting `approvals_seen` — and it is
invisible without asking what the *retained* set is keyed on.

**Consequence.** `focus_session` now keeps `approvals_seen` and `flushed_prompt_ids`, resets
`withdrawn_approvals` (which describes the session being left, and made the switched-to session's
activity line hedge about a withdrawal that never happened there), and refuses the switch entirely
while an answer is in flight. `prompt_view` (`talaria/domain/projection.py`) gained the focused
session filter as second-line defence: a prompt belonging to a session Talaria no longer shows would
render an answer control that `respond_to_prompt` refuses every keystroke into.

**Generalizable rule.** When a dedupe or tombstone set outlives the scope its keys are minted in,
check what makes the keys unique over the *set's* lifetime rather than over the scope's. A key that
is unique per scope and a set that survives across scopes is a collision waiting for the first
caller that revisits a scope.

### A whole-queue resolution has to latch the ids it swept but did not take, or a failed single answer resurrects a control the gateway already resolved

**Author.** unit U2 of the v0.2 plan, while binding `escape` to decline
(`talaria/ui/app.py:deny_all_approvals_live`, `talaria/domain/state.py:latch_resolved_prompts`)

**Evidence.** `approval.respond {all: true}` resolves every entry in the gateway's queue, and
Talaria's own accounting already knew that: `DenyAllScope` splits what the call *took* out of the
registry from the approvals `already_in_flight`, whose own single `approval.respond` has not come
back yet, precisely so the transcript can name the second group without claiming they were denied.
What no code did was act on it. When one of those in-flight answers returned a definite `not_sent`,
its own owner did the correct thing for a call that reached no socket — `restore_prompt` put the
control back — for an approval the deny-all had already resolved at the gateway. The gateway emits no
second expiry for an approval, so the resurrected card stays on screen, live-looking and unanswerable
in fact, for the rest of the session.

**Mechanism.** Two owners for one prompt, each locally correct. The single answer owns the prompt's
outcome; the deny-all owns the gateway's queue. `not_sent` is a true statement about the *call* — it
reached no socket — and a false statement about the *question*, which a different call resolved. The
existing tombstone set, `flushed_prompt_ids`, is exactly the mechanism for "this may not come back",
and `restore_prompt` already consults it; nothing was writing into it from the resolution path. The
fix is one pure transition (`latch_resolved_prompts`) applied to `taken` **and**
`already_in_flight`, and only when the deny-all was not itself a definite `not_sent` — the one
outcome where the gateway resolved nothing and the cards must go back.

**Consequence.** A resolved deny-all latches every id its `all` flag reached. The same latch covers
F4's interrupt sweep for free, because that sweep resolves approvals through the same deny-all call.
A single decline keeps the unchanged discipline: restore on definite `not_sent`, latch on every other
known outcome.

**Generalizable rule.** When one call resolves work that other in-flight calls also own, the
resolution must tombstone every id it covered — not only the ones it took. A per-call outcome is a
statement about that call, and a rollback driven by it is only safe while no other call can have
settled the same question.

## 2026-08-08

### "The project is abandoned" and "the owner is unreachable" are separate questions, and only the second one decides what to do about it

**Author.** the v0.1.0 release preparation, researching a PEP 541 name claim for `talaria` on the Python Package Index

**Evidence.** The plan filed a step to request the `talaria` name through PEP 541, PyPI's process for claiming names from abandoned projects. Every abandonment signal was present and then some: one release ever, version 0.2.0 uploaded **2010-06-19**, a 12,758-byte tarball, no surviving source repository anywhere public, and — strongest of all — the package's own metadata carrying the classifier `Development Status :: 7 - Inactive`. The author had declared it dead himself.

Then the owner was checked rather than assumed. The homepage recorded in the 2010 package metadata still resolves and redirects to a live personal site. The matching account on GitHub has 128 public repositories and profile activity dated **2026-06-05**, ten weeks before this was written. The project is abandoned; the person is not.

**Mechanism.** The two facts feel like one because abandonment is usually inferred *from* silence, so a dead project and a vanished author normally arrive together. When they come apart, the evidence for the first is exactly as strong as before and the correct action inverts completely. PEP 541 exists for disputes that cannot be settled directly; its issue template makes "Contact and additional research" a required field for that reason. Filing against a reachable, active maintainer skips the obvious step, spends volunteer moderator time on a conversation two people could have had, and asks a stranger's property be reassigned without asking the stranger.

The generalisable failure is doing the research that supports the plan and stopping there. Every check performed — release dates, classifiers, repository searches — was aimed at the question "is this project dead?", which was the question whose expected answer justified the step already written down. Nobody had asked the question that could have changed it.

**Consequence.** Step S5 became "write the letter, and file the PEP 541 request only after a reasonable wait with no reply", with both artifacts drafted in `docs/plans/2026-08-08-pypi-name-request.md`. Nothing about the v0.1.0 release depends on the outcome; it installs from a git tag either way.

**The letter was never sent.** Later the same day the step was deferred entirely — not because the finding was wrong, but because of it: asking an active person for a name is a favour, and Talaria could not yet promise it would keep the name. See [DECISIONS.md](DECISIONS.md#the-talaria-name-on-the-python-package-index-is-not-asked-for-yet-because-the-project-cannot-yet-promise-it-will-keep-it) for the reasoning and the reopen condition.

**Generalizable rule.** Before invoking any process that exists for unreachable parties — name claims, abandoned-account recovery, escalation over a non-responder — spend two minutes checking whether the party is reachable. Evidence that the *artifact* is dead says nothing about whether the *person* is, and only the second fact chooses the procedure.

## 2026-08-07

### A source distribution built from a deny-list ships untracked working-tree files, so the contents of a release artifact depend on whose machine built it

**Author.** the v0.1.0 release preparation, which built a wheel only to confirm the dynamic version resolved and then read the tarball out of habit

**Evidence.** `uv build` on a clean checkout produced `talaria-0.1.0.tar.gz` containing `.claude/settings.local.json`. That file is not committed — `git ls-files .claude` returns nothing — and it is not ignored; `.gitignore` names `.claude/saga/` only. It was 35 bytes holding one output-style preference, so the exposure was nil, but it reached a distributable artifact by a route nobody had chosen. The tarball also carried `platform-specs/`, `docs/`, `.github/` and the whole superseded TypeScript tree, at 1.1 MB against a 300 KB wheel. Fixed in `pyproject.toml` by giving `[tool.hatch.build.targets.sdist]` an explicit `include` allow-list; the rebuilt tarball holds `talaria/`, `README.md`, `LICENSE`, and the two files hatchling generates.

**Mechanism.** Hatchling's default sdist selection is *everything in the project directory that version control does not ignore*. The word doing the damage is "ignore": untracked-but-unignored is a third state, and it is the state every machine-local scratch file passes through. So the default is not "ship what is in the repository" — which is what it looks like, and what it behaves as on a fresh CI checkout — it is "ship the repository plus whatever the builder happened to leave lying around". The failure is invisible on the machine most likely to catch it, because continuous integration always builds from a clean clone.

This is the general shape of a deny-list guarding an open set: it can only exclude what somebody anticipated. An allow-list inverts the default so that a file nobody thought of is excluded by construction rather than by vigilance. For a public repository shipping artifacts, that inversion is worth the small cost of naming three paths.

**What it did not catch, and why the fix is still worth it.** The v0.1.0 release is built in GitHub Actions from a fresh checkout, where no untracked file exists, so this defect would not have shipped anything. The reason to fix it anyway is that "the artifact is clean" was true by accident of build location rather than by any property of the build, and the first local `uv build` before an upload would have ended that.

**Generalizable rule.** Before a project's first release, extract the artifact and read its file list. Packaging defaults are deny-lists over the working tree, and a deny-list cannot exclude what nobody anticipated — so name what ships.

### A gate row that no action by the graded subject can move is mis-scoped, and that is a diagnosable condition rather than a judgement call

**Author.** the row-13 re-scoping pass, after the operator answered the scoping question with "we are grading Talaria"

**Evidence.** Row 13 of the v0.1 daily-driver verdict read "**R1** — the environment carries no credential" and sat at `partially unmet` for five days. Its final residual was an inherited `HERMES_DASHBOARD_SESSION_TOKEN`: exported by the operator's shell before Talaria starts, snapshotted by the kernel at `exec`, served from `/proc/<pid>/environ` for the life of the process. Two separate attempts to close it — deleting the variable from the credential chain on 2026-08-06, removing the endpoint-URL route on 2026-08-07 — each removed a real thing and moved the row not at all. The row cleared only when it was re-titled to "**R1** — Talaria places no credential in its environment" and the inherited value was scoped out on a named condition.

**Mechanism.** The row's subject and its requirement's subject had drifted apart without anyone noticing, because the row was named after the requirement. R1 grades a *machine state* — a running process's environment. The table grades *Talaria*. As long as the row's title asserted the requirement, no amount of work on Talaria could satisfy it, and each removal produced the demoralising shape of a real security improvement that moved no grade. The tell is mechanical and worth naming: **if you can enumerate the actions available to the graded subject and none of them changes the grade, the row is grading something else.** That is checkable without a judgement about whether the requirement matters.

The correction is not to relax the requirement. R1's environment clause is still not met when an operator exports a credential, that sentence is unchanged in the verdict document, and the test asserting the failure is untouched. The correction is to make the row's title say what the row actually grades, so the grade and the prose stop contradicting each other — and to state the exclusion as a falsifiable condition rather than a convenience.

**What made this one safe to do, where the same move would usually be suspicious.** Re-scoping a row is how a gate gets closed dishonestly, and this repository has been burned that way twice. Three things distinguished it. The exclusion's falsifier is four tests that already exist and run every suite — not an experiment somebody has to remember to perform, which is the weaker form the `terminal.read.respond` exclusion had to settle for. The excluded fact stayed measured and named, in the row, in the prose and in a test that asserts the failure. And the consequence — that this was the last blocking row, so the verdict would flip to READY — was worked out and put in front of the decision-maker *before* the decision, not discovered while writing the diff.

**Generalizable rule.** When a gate row will not move under any action available to the thing it claims to grade, stop trying to satisfy it and check whether the row is named after a requirement whose subject is broader than the table's. Fix the title, scope the excess out with a continuously checked falsifier, and leave the requirement's own wording alone.

### A "revisit when" condition had already been satisfied for two days by code in this repository, and nobody checked

**Author.** the row-13 residual pass, which set out to report what removing the endpoint-URL credential route would cost

**Evidence.** `DECISIONS.md`'s 2026-08-06 entry deferred removing route 1 — a `token` on `TALARIA_GATEWAY_URL` — and filed it under **Revisit when.** *"Hermes gains an HTTP or file-based way to hand a client its session token directly."* `talaria/transport/refresh.py` had shipped on 2026-08-04 and does precisely that: `talaria refresh-credential` fetches the dashboard index over plain HTTP, unauthenticated, and reads the injected session token out of the page — "precisely what the dashboard's own web UI does on every load", in the module's own words. The same entry's rejection also asserted that "`talaria record`'s design leans on `TALARIA_GATEWAY_URL` resolving both halves". Measured on 2026-08-07 with `env -i HOME=$HOME PATH=/usr/bin:/bin TERM=dumb .venv/bin/talaria record --out …` against a live Hermes: it authenticated and recorded a `gateway.ready` frame from the `0600` credential file alone, whose `url` key had supplied endpoints since before the entry was written.

**Mechanism.** Both claims were about the state of the world, and both were written from what the author remembered of the world rather than from a check. Neither is a subtle call: one is a two-command experiment, the other is one file read in this repository. What made them survive is that a deferral produces no failing test, no red CI, and no symptom — it produces a document that reads as considered. The rejection was even *correct in form*: it named a condition, it named a cost, it recorded the residual rather than dropping it. Every quality signal was present except the one that mattered, which is whether the premises were true.

**Cost of the delay.** One day, because the residual came up again quickly. That is luck. The entry's own "Revisit when" was the mechanism meant to catch this, and it would not have fired on its own — it names a condition nobody was watching for, about a capability that already existed.

**Generalizable rule.** A deferral rests on claims about the world, so verify them the way you would verify a bug report: before writing "out of scope" or "blocked on X", run the check that would refute it, and before writing a **Revisit when** condition, confirm it is not already true. A condition that is already satisfied when written does not read as an error — it reads as patience.

### A baseline read from Hermes source, and a stub built from the same reading, agreed with each other and were both wrong

**Author.** the first reply-side pass ever run over the recording corpus, which found two wrong pins in the thirteen shapes it checked

**Evidence.** `talaria/domain/compat.py` pinned `approval.respond` as returning `{"resolved": "bool"}`. Three live replies in the corpus carried `{"resolved": 0}`, `{"resolved": 1}` and `{"resolved": 0}` — JSON integers, never `true` or `false`. The gateway handler returns `resolve_gateway_approval(...)` verbatim, and that function is typed `-> int` and documented "Returns the number of approvals resolved (0 means nothing was pending)" (`tools/approval.py:2490-2505`). The same pass found `session.resume` returning a `messages_omitted` key the baseline did not record at all, set on all three of that method's success paths (`methods_session.py:466`, `:551`, `:712`). Two wrong pins out of the thirteen evidence-only shapes, neither of which any test had ever contradicted.

**Mechanism.** The baseline was transcribed by reading Hermes's source. The stub gateway that the compatibility tests run against was transcribed from *the same reading*. So the tests asked "does the check behave correctly when a reply matches the pin" and answered yes, with a reply the pin was written to match — a closed loop with no external input. `tests/transport/test_compat_baseline.py` says as much in its own docstring ("a stub answers every name it is asked… that is precisely what it cannot testify about"), and the gap it names is exactly the one that hid these two. The only thing outside the loop is a reply from a real gateway, and nothing had ever compared one against the pin.

**Why nothing misbehaved.** `talaria/ui/app.py:527-529` already read `resolved` with `isinstance(resolved, int) and not isinstance(resolved, bool)` and rendered "*n* resolved". The consuming code had the right model; only the record of what Hermes returns was wrong. That is why five days of live use produced no symptom — and why the error was invisible to every route except comparing a reply to the pin.

**Validation.** Both pins corrected on the source line that confirms them, not on the reply alone. `tests/domain/test_recorded_reply_shapes.py` stores the recorded top-level shape of every evidence-only reply in the corpus — kinds only, never values, because a real `session.resume` reply carries the operator's message text and a real `paste.collapse` reply carries a local path — and runs the production `compare_shape` against each, so reverting either pin fails. Full suite 1332 passed before the new module, 1347 after.

**Generalizable rule.** When a pinned contract and the fixtures that test it come from the same reading of a source you do not control, no test in that set can catch a misreading. The only evidence that counts is a message the other system actually sent — and if you have a recording corpus, comparing it against the pin costs one pass and is worth running before the pin is trusted.

### "Provoking it means installing a credential-capturing skill" overstated the cost by describing the realistic use case instead of the minimum trigger

**Author.** the operator asking what a credential-capturing skill actually is, which turned a deferred decision into a ten-minute run

**Evidence.** `secret.respond` had been the single method blocking row 6, recorded as "not attempted" because provoking it was said to require installing or configuring a credential-capturing skill on the operator's own machine. Reading the trigger instead of paraphrasing it: `tools/skills_tool.py` fires the secret-capture callback for any skill whose frontmatter declares a `required_environment_variables` entry not already persisted in `~/.hermes/.env` — the variable's purpose is never inspected. The gateway's callback branches on the answer first (`val = _block("secret.request", …)` then `if not val:` returns `skipped`) so an empty answer never reaches `save_env_value_secure`, and `save_env_value_secure` itself returns `validated: False` — nothing is checked against any service. The run that closed the row used a throwaway skill declaring one variable nothing reads, answered with an empty field, and deleted afterwards. No credential existed at any point.

**Mechanism.** The description was written from what such a skill is *for* rather than from what the code branches on. Both halves of the overstatement came from that: "credential" is what the variable usually holds, not what the callback requires, and "installing and configuring" is what adopting a real skill costs, not what one file on disk costs. Neither is wrong as a description of the feature; both are wrong as a description of the trigger, and the trigger is what a provocation has to reproduce.

**The cost of the error.** It converted a ten-minute task into a decision requiring the operator's authorisation, and it did so in a document whose whole purpose is to say precisely what remains. The row sat one method short overnight on a sentence.

**Generalizable rule.** State a provocation's cost as the minimum that reaches the branch, not as the realistic use case that would reach it — and derive that minimum from the condition in the code, not from what the feature is for. This is the same failure as the `command.dispatch` entry below, in the opposite direction: that one described a branch in the remote system's vocabulary, this one described it in the feature's.

### A checklist step marked "provocation not established" was a two-line derivation from source, and the search it recommended would not have found it

**Author.** driving F2 through F6 live to move row 6 of the v0.1 gate

**Evidence.** `docs/plans/2026-08-07-f2-f6-operator-checklist.md` marked `command.dispatch` as having no established provocation, reasoning that the commands it serves are assembled at runtime from the operator's own config and installed skills and so are "not derivable from source". Its advice was to work down the catalogue looking for a command that errors on `slash.exec`. Two reads settled it instead: `talaria/ui/app.py` calls `command.dispatch` whenever the `slash.exec` RPC returns not-`ok`, full stop; and Hermes's own test `test_slash_exec_rejects_skill_commands` says in its docstring "slash.exec must reject skill commands so the TUI falls through to command.dispatch", asserting error code 4018. Any skill command therefore takes the fallback, and the first one tried did. The same two-read approach then produced exact triggers for `sudo.respond` (the terminal tool's sudo-password callback, which is skipped entirely on a host with passwordless sudo) and `terminal.read.respond` (a desktop-renderer tool that reports itself unavailable anywhere else).

**Mechanism.** The checklist asked the wrong question. "Which commands does this serve?" genuinely is not derivable — it depends on installed skills. "What makes Talaria take this branch?" is one `if` statement, and it is the question that matters, because the branch is Talaria's and only the *condition* had to be reproduced, not the whole category of commands satisfying it. Writing the step in the remote system's vocabulary instead of the local branch condition turned a two-minute derivation into an open-ended search — and that search would have been slow *and* inconclusive, because a catalogue command that happens not to error proves nothing about whether the fallback works.

**What was correctly marked.** The other three "not established" steps stayed hard for real reasons: one needs a credential-capturing skill installed on the operator's machine, one needs a host without passwordless sudo, one appears to need a desktop renderer. Three of the four cautions were right, so the lesson is not that the caution was wrong.

**Generalizable rule.** Before recording that a code path cannot be provoked, find the local branch that reaches it and read its condition. "Unreachable" is a claim about a condition, not about a feature — and a step written in the remote system's vocabulary hides the condition that would have answered it.

### The picker marked the wrong model after a switch, and no amount of refetching could have fixed it — the gateway does not publish the fact at all

**Author.** the operator's first report against the modal picker: "after making the selection and then re-opening the modal with `/models` the current model isn't what is currently selected in the model list"

**Evidence.** `/models <n>` dispatches `/model <name> --provider <slug>` over `slash.exec`, and Hermes's own reply names its scope: "(session only — add `--global` to persist)". The marker that failed to follow it came from `ProviderCatalog.current_model`, decoded from the `model` field of `GET /api/model/options`. That field is built by `build_models_payload(load_picker_context(), …)`, and `load_picker_context()` is sixteen lines of `load_config()` — it reads `config.yaml` off disk (`hermes_cli/inventory.py:79-105` at `f1470ec76`). The endpoint's own docstring says so from the other direction: "`profile` scopes the picker context (current model/provider …) so the Models page reads the SAME profile `/api/model/set` writes."

**Mechanism.** Two different facts were arriving under one name. `GET /api/model/options` reports the model a **new** session on that profile would start with; `slash.exec` changes the model the **running** session uses. Neither writes to the other's store, so after a switch the catalogue returns byte-identical bytes forever. Talaria had named its field `is_current` — the ambiguous word — and the ambiguity is the entire defect: the marker was not stale, it was answering a different question correctly.

**The fix that would not have worked, recorded because it is the obvious one.** Refetching the catalogue on picker open. It costs an HTTP round trip on every open, it adds a failure mode where there was none, and it returns exactly the same answer — the source it reads was never written to. A caching bug and an "asking the wrong store" bug present identically from the outside (a value that will not update), and the first fix anyone reaches for only helps with one of them.

**What was built instead.** `SessionModel` in `talaria/ui/picker.py` records the switch Talaria itself made, keyed by the session id it was made on, and is written only on `RpcOutcome.confirmed` — an `unknown` outcome means the call went out with no reply, so the model may or may not have changed and Talaria will not claim it did. `SelectableRow.is_current` is renamed `is_profile_default`. Both facts render, separately annotated, so a diverged pair reads as two true statements rather than one contradiction.

**Generalizable rule.** When a value that should have changed did not, establish which store the read actually reaches before treating it as staleness. And when a remote publishes a field called `current`, make the local name say *current for what* — `is_current` cost a correct-looking marker on the wrong row, and `is_profile_default` could not have.

### The dialog numbered its rows from the top of each stage while a docstring claimed those numbers were the ones `/models <n>` takes

**Author.** driving the fixed picker against a live gateway before committing it, entirely to confirm an unrelated fix

**Evidence.** Opening `/models`, descending into the third provider, and reading the pane showed its ten models numbered `1.` through `10.`. The listing numbers those same models 14 through 23 — `flatten_selectable` numbers across every provider in one sequence, and that number is what `select_model` resolves. So the screen said `1. gpt-5.6-sol` while `/models 1` selected a model belonging to the first provider. The dialog's own `_row_text` docstring asserted the opposite in as many words: "`/models <n>` still accepts it from the composer, so the two surfaces agreeing is worth the width."

**Mechanism.** The number came from `enumerate` over the window — `offset + position + 1` — which is the row's place on the stage. The listing index it was standing in for lived in `Choice.payload`, one field away, and the two coincide exactly on a flat single-stage listing. Profiles are a flat listing, so profiles were right; the model picker's second level is the only place they diverge, and it diverged silently. The full suite passed: every assertion about numbering had been written against the flat case or against the first provider, where position and index are the same number.

**How it surfaced, which is the part worth keeping.** Not a test — 1,331 of them passed on the defect. It was visible in the first screenful of a live run, in a session opened to check something else entirely. The same run also caught a provider row wrapping to a second line because two annotations had been stacked on it. Both are one-look defects and neither is a plausible unit test to have written in advance.

**Generalizable rule.** A rendered number that stands for an identifier elsewhere must be carried as that identifier, not recomputed from position — they agree in the simple case, which is exactly why the recomputation survives review. And a docstring claiming two surfaces agree is a testable claim: assert it, or the docstring becomes the thing that convinces the next reader not to check.

## 2026-08-06

### Six units of work landed and the release gate's live-evidence row did not move, because the only unit whose product was evidence produced a checklist instead

**Author.** unit U7 of the model-picker plan, re-grading rows 6, 13 and 19 of `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md`

**Evidence.** The plan ran six units — the admin HTTP surface, the model picker, the credential decision, the profile picker, the default-model picker, and the scripted live acceptance run. Re-grading row 6 by enumerating outbound `method` fields across every frame log in `~/.talaria/recordings` found **eight distinct methods of the required eighteen**, identical to the set the row already named on 2026-08-05. The corpus had gained nothing: its newest header reads `2026-08-04T19:43:17.075Z`, and re-deriving the aggregate sha256 over the directory still yields the `bd69e537f1d9…` prefix the document was written against two days earlier. Unit U6's deliverable, `docs/plans/2026-08-06-u6-row19-operator-checklist.md`, is a well-specified six-step checklist still carrying `status: ready-for-operator`.

**Mechanism.** Units whose product is code close themselves — the tests either pass or they do not, and merging is the completion signal. A unit whose product is *evidence from a live system a person must drive* has no such signal, so the agent-executable part of it (write down precisely what to run) completes and looks like completion, while the part that actually moves the gate waits on a human sitting down at a terminal. Both halves ship in the same commit, under the same unit number, and a status roll-up that counts finished units cannot tell them apart. The gate is only protected from this because row 6 is graded by counting frames rather than by reasoning about which units ran: had it been re-graded on "six units of picker work happened, so live coverage widened", it would have improved on nothing.

**The re-grade's actual outcome, so the record is unambiguous.** Row 6 stays `inferred` (ten of thirteen evidence-only methods have zero runtime evidence, named individually now rather than counted). Row 19 stays `unmet` (no checklist step executed). Row 13 stays `partially unmet` — its open precedence question *was* decided by unit U3, which narrows the reason without clearing the row, and U3's own decision record forbids grading it `met`. The verdict stays **NOT READY** on all three.

**Generalizable rule.** Grade an evidence row by re-deriving the measurement, never by reasoning about which work has since happened — and when a plan contains a unit whose deliverable requires a human at a live system, track "checklist written" and "checklist executed" as two separate states, because the first is what an agent can finish and the second is the only one a gate may read.

### A structural absence test written for one decision quietly encoded a broader one, and the next legitimate feature that needed the broader thing tripped it

**Author.** unit U5 of the model-picker plan, adding `POST /api/model/set` to `talaria/transport/admin.py`

**Evidence.** U4's `test_the_admin_client_has_no_way_to_set_the_active_profile` (`tests/transport/test_admin.py`) asserted `assert code.count("urllib.request.Request(") == code.count('method="GET"') == 1` against the module with docstrings and comments stripped. Its docstring named the guarantee as KTD5 — "Talaria never calls `POST /api/profiles/active`" — but the assertion it wrote checks something strictly larger: that no request in the entire module is ever anything but a GET. U5 needed a real POST for an unrelated, sanctioned write (`POST /api/model/set`, whose own effect and non-effect Hermes's docstring names explicitly), and the test failed on the first run — not because KTD5 was violated, but because the test's literal assertion outran the decision it was written to protect.

**Mechanism.** A source-level absence check is easy to write more strongly than the decision requires, because "no POST in this module" is a simpler sentence to encode than "no POST reaches this one path" — counting `method="GET"` occurrences is one line; proving a specific call site's path argument is a different call site's constant takes an AST walk. The simpler assertion was correct at the moment it was written, since KTD5 and "no POST at all" happened to coincide when the module had exactly one write it refused to make. They stopped coinciding the moment a second, legitimate write joined the module, and nothing about the test's own text said which half of "no POST anywhere" — the part that mattered (no `/api/profiles/active`) or the part that was incidental (no POST, full stop) — was the actual guarantee.

**How it was repaired rather than deleted.** The fix re-derived the check from the decision's actual words: parse `AdminClient` with `ast`, confirm `list_profiles` never calls the module's POST helper, confirm exactly one method (`set_default_model`) does, and confirm that method's POST always targets the `MODEL_SET_PATH` constant by name. The literal-path absence check (`"/api/profiles/active" not in code`) survived unchanged — it was never over-broad, only the verb-count check next to it was.

**Generalizable rule.** When a test's assertion is stronger than the sentence its docstring uses to justify it — "no X anywhere" standing in for "no X *reaching this one place*" — treat the gap as latent breakage waiting on the next legitimate X, not as extra safety margin. Write the assertion at the same granularity as the decision it protects, even when that costs an AST walk instead of a substring count; the substring count is the version that fails for the wrong reason later.

### A 65-character return key passes `execution_spec.py validate` and then kills the run four units in, because the limit belongs to the API and the validator does not know it

**Author.** driving `/work` for the model-picker plan; the workflow halted at U4 after U1, U3 and U2 had completed

**Evidence.** `Workflow` returned `API Error: 400 tools.20.custom.input_schema.properties: Property keys should match pattern '^[a-zA-Z0-9_.-]{1,64}$'`. The offending key was U4's return `credential_refusal_surfaces_as_credential_unavailable_with_reason` — 65 characters against a 64-character ceiling, one over. The same spec had passed `execution_spec.py validate --require-receipts` three times, including immediately before launch, and passed again after the rename. The next-longest key in the spec is 57 characters, so nothing else was near the edge.

**Mechanism.** A unit's `returns` list is compiled into a JSON Schema whose *property keys* are those strings, and that schema is submitted as a `StructuredOutput` tool definition. The constraint is therefore the API's tool-schema property-key pattern, which the local validator has no reason to model — it checks the spec's own grammar, not the wire format of an artifact derived from it two steps later. Nothing catches the key between authoring and dispatch, so the first observer is the model API, at the moment that unit is spawned.

**Why the failure shape is the expensive part.** It is not a fast failure. Cost admission had narrowed the run to one agent at a time, so U1, U3 and U2 ran to completion first — roughly 52 minutes and 503k subagent tokens — before U4 was spawned and rejected. A schema-shaped defect surfaced as a mid-run halt with three units of uncommitted work in the tree. The `resumeFromRunId` cache made the recovery cheap (the three completed units replay from cache; only the edited call onward re-runs), but that is a property of the runtime, not of the spec being safe.

**Generalizable rule.** Descriptive `returns` keys drift long — every one of this spec's reads like a sentence, which is the point. Before dispatch, assert every return key against `^[a-zA-Z0-9_.-]{1,64}$` directly; `validate` passing is not evidence the keys will survive contact with the API. The check is one regex over a list and it belongs next to the emit step, not in a postmortem.

### Removing the top level of a precedence chain silently promotes the level beneath it, and the tests that could tell two credentials apart were the first casualty

**Author.** unit U3 of the model-picker and v0.1-closure plan, removing `HERMES_DASHBOARD_SESSION_TOKEN` from the credential chain (KTD8)

**Evidence.** `talaria/transport/credentials.py`'s `_resolve` had four levels; deleting the first left `TALARIA_GATEWAY_URL`'s `token` query parameter at the top. `tests/recorder/test_command.py::test_the_dialled_url_carries_the_credential_exactly_once` then failed with `['NOT-A-REAL-STALE-0000'] != ['NOT-A-REAL-CANARY-8ae13c']` — not because the "exactly once" property broke, but because the test's whole setup depended on the endpoint's token and the real credential being *different values from different levels*, which the removal made impossible to arrange that way.

**Mechanism.** A test that distinguishes two sources needs two sources. That test put a deliberately stale token on the endpoint URL and the real one in the environment variable, so a dial URL carrying the stale value proved the strip-then-append in `AttachTarget.dial_url` had failed. With the environment variable gone, the endpoint's token *is* the credential, and the two strings collapse into one — at which point the assertion compares a value against itself and the defect it guarded becomes invisible. The failure was loud only because the two literals happened to differ; a test written with one literal would have gone green and stopped guarding anything.

**The operator-visible half, worth saying out loud.** A stale `?token=` left on an exported `TALARIA_GATEWAY_URL` now outranks a credential file that `talaria refresh-credential` has just rewritten. That ordering is unchanged — the endpoint URL always outranked the file — but it used to sit two levels down and now sits at the top, so the number of ways an operator can be quietly served a stale credential went up by removing a route rather than adding one. `README.md` names the file as the route to prefer.

**How it was re-expressed rather than weakened.** The two values were separated through the *other* seam that still holds them apart: the stale token rides the command-line endpoint override, which `AttachTarget` strips, and the real one rides the exported endpoint. Same two literals, same assertion, same defect guarded.

**Generalizable rule.** When you delete a level from a precedence chain, grep the tests for every pair of literals that existed only to tell that level apart from another one. Each pair is either re-expressed against two surviving sources or it silently degrades into a tautology — and a tautological assertion is worse than a deleted one, because it still reports green.

### `git log -S` on a shallow checkout dates every line to the single commit it has, and answers with total confidence

**Author.** pinning the HTTP credential form against Hermes source (unit U1 of the model-picker plan)

**Evidence.** Deciding whether Talaria could send only Hermes's newer `X-Hermes-Session-Token` header turned on one question: how old is that header? `git log --oneline -S'X-Hermes-Session-Token' -- hermes_cli/web_server.py` in the installed checkout at `~/.hermes/hermes-agent` returned exactly one commit — `863e31318`, dated today, which is also `HEAD`. Read at face value that says the header shipped hours ago, which would have made "send only the new header" an obvious mistake and "send only Bearer" the obvious answer. `git rev-list --count HEAD` returns **1** and `.git/shallow` exists: the clone has no history. The pickaxe had reported the only commit it could see, for every line in the repository.

**Mechanism.** `-S` counts occurrences of a string across a diff and reports commits where the count changed. Against a shallow clone, `HEAD` has no parent, so every file reads as wholly added in that one commit and every string in the repository "first appears" there. The result is indistinguishable in form from a real answer: same output shape, same plausible date, no warning, exit status zero. A tool that cannot know is not silent — it is confidently wrong, and it is wrong in the direction of "this is brand new", which is the direction that most changes a compatibility decision.

**What made it survivable.** The claim was load-bearing enough to be worth a second source, and the second source contradicted the first by being unable to confirm it. Two cheap probes — `test -f .git/shallow` and `git rev-list --count HEAD` — cost seconds and turned a hard finding into a known unknown. The decision was then made on evidence that did exist: Hermes's own docstring calls the Bearer path "legacy… for backward compatibility with older dashboard bundles", which establishes the ordering of the two headers without needing either one's date. Talaria sends both.

**Generalizable rule.** Before believing any `git log`, `git blame`, `-S` or `-G` result about *when* something appeared, establish that the repository has the history to answer — `git rev-list --count HEAD` and `.git/shallow`, or `git log --oneline | wc -l`. Shallow clones, squashed imports, and vendored snapshots all produce archaeology that is fluent and false. More generally: when a history query returns a date equal to `HEAD`'s, treat that as a symptom of a truncated repository until proven otherwise, not as a finding. And when the history genuinely cannot answer, look for a claim in the *source text* — a docstring saying "legacy" ordered the two headers here without any dates at all.

### The check that was supposed to catch an inverted verdict passed when the verdict was inverted

**Author.** building the gating-document check that closes DRIFT-04's general case

**Evidence.** `tests/docs/test_gating_documents.py` asserts that a gating document's machine-readable block states the same verdict the document itself does. Written the obvious way, it asked whether the declared verdict appeared in any heading — `assert any(gate.verdict in heading for heading in headings)`. Six mutations were run against the finished module to check each assertion could fail. Five fired the intended test and only that one. The sixth — flipping the block's `verdict: NOT READY` to `verdict: READY` while the document still read "Talaria v0.1 is **NOT READY** as a daily driver" — stayed green: nine passed. `"READY" in "Talaria v0.1 is NOT READY as a daily driver"` is `True`, because the wrong verdict is a substring of the right one. The check now compares the declared verdict against the heading's emphasized span exactly, and the same mutation fails.

**Mechanism.** Negation in English is usually a *prefix*, so the false claim is a substring of the true one — `READY`/`NOT READY`, `met`/`unmet`, `supported`/`unsupported`. Any containment test over prose therefore passes for the inverted claim as readily as for the correct one, and it passes *more* readily the more emphatic the document is, because a longer, more explicit heading contains more substrings. The failure is invisible from the passing side: a green containment assertion looks identical whether it matched the claim or matched the negation of the claim.

**Why it survived writing and would have survived review.** The assertion reads correctly in English — "the verdict the block declares appears in a heading" is exactly the intent, and the code says that. Nothing about the line looks wrong; the defect lives in the gap between `in` and *is*. It was caught only because the module was mutation-tested before being trusted, which took about five minutes and was the whole reason the sixth case existed.

**The part worth keeping is where it was found.** The module's entire purpose is to stop a gating document from asserting something the evidence contradicts. Shipped as first written, its verdict check would have permitted a block claiming READY on a document that says NOT READY — the strongest possible version of the failure it exists to prevent, in the test written to prevent it. That is the second time in two changes on this thread that the defect being fixed reappeared one level out, inside the artifact certifying the fix.

**Generalizable rule.** When a test compares a claim against prose, never use containment for a value whose negation contains it — compare against a delimited span exactly. More generally: a new check is not evidence until each of its assertions has been observed failing for the reason it exists. Write the mutation for the case where the check is *inverted*, not only where it is absent; absence is the easy half, and the inverted case is the one containment silently permits.

## 2026-08-05

### Widening a redactor is a three-file change, and a unit test of the redactor reports success after only one of them

**Author.** closing the P2 URL-fragment gap left open by the code-review gate on the credential-and-bridge-drift remediation

**Evidence.** `talaria/recorder/redact.py` — `redact_url` now withholds URL fragments (divergence 5). Making only that change, and testing it only through `redact_url`, would have left credentials in fragments reaching disk from frame bodies while the suite stayed green. Verified by deleting each branch in turn and counting the red across `tests/recorder/test_redact.py` and `tests/transport/test_attach.py`: the gate branch in `_redact_credential_url` fails **exactly one** test out of 149, `test_a_credential_in_a_frames_url_fragment_is_withheld_too`, and that test exists only because the hazard was anticipated.

**Mechanism.** `redact_url` is not applied to every string in a frame. `_redact_credential_url` gates it, and the gate is deliberately narrow so the corpus keeps its harmless URLs: it returns early unless the value has userinfo, or a query parameter with a denied name. `ws://h/api/ws#token=…` has neither. So the redactor and its gate disagree about what counts as a credential-bearing URL, and the gate wins — silently, because a value that never reaches `redact_url` is never compared before and after. The frame-log *header* goes through `redact_url` directly and would have been fixed; every URL in a frame *body* would not have been; and a unit test of `redact_url` cannot tell those two apart.

The third file is the test harness, for the opposite reason. `tests/recorder/test_equivalence.py`'s `_is_authorized_url_divergence` pinned `ts.fragment == py.fragment` as a component that must survive untouched, so a Python redactor withholding more than the TypeScript reference reported as `parsed frame value differs` — which reads as a port bug, not as the intended divergence. A security widening in this module therefore lands in three places at once: the redactor, the gate that decides whether to call it, and the comparator that decides whether the difference is authorized.

Adding the comparator branch is not enough on its own either. The fixture corpus had no URL with a fragment in it, so the new branch was unreachable and untested until `tests/recorder/fixtures/equivalence_corpus.json` gained one — the same gap the module docstring already records for divergences 2 and 4, repeated because the fixture is where it hides. Confirmed by reverting the comparator with the fixture frame in place and watching the harness fail on `seq 22`.

**Generalizable rule.** When a function is reached through a gate that re-decides the same question, changing the function changes nothing the gate excludes — so pin the change through the *outermost* caller (`redact_frame`, not `redact_url`), and count which tests go red when each branch is deleted. If deleting a branch turns nothing red, the branch is either dead or the test is passing for another reason; both are worth knowing before the commit, not after.

### A subcommand can require the exact thing the rest of the module forbids, and every test still passes

**Author.** post-v0.1 conformance audit, DRIFT-03 remediation (plan `docs/plans/2026-08-05-credential-and-bridge-drift-remediation-plan.md`, unit U2)

**Evidence.** `talaria/cli.py` — `record`'s positional argument was required and its own help text read `ws://127.0.0.1:9119/api/ws?token=<token>`; `README.md:78` printed that command for operators to copy. `talaria/recorder/command.py` took the URL string and handed it straight to the connector. R9 forbids exactly this: attach credentials must stay out of command-line arguments, shell history, and process listings. The audit found it by running the command with a canary value and reading the value back out of `ps -ww -Ao pid,command` from a separate process — not by reading the code.

**Mechanism, and it is a coverage shape rather than a coding mistake.** Every control R9 needs was already built and working. `LoopbackTokenProvider` walks an environment-then-file-then-prompt chain that never touches argv. `AttachTarget` strips credential query parameters at construction, so the object the rest of the system holds is credential-free by invariant. `redact_url` withholds both the query credential and URL userinfo. `talaria refresh-credential` exists so the file route is one command that prints nothing secret. What was missing was a route from `talaria record` into any of it: the subcommand predates the transport module and was never rewired when the chain arrived, so it kept its own URL-shaped door while the building around it got locks.

The reason nothing caught it is narrower and more useful than "no test covered it". The process-surface sweep that measures R9 does exist, and it does launch a real process holding a real credential and search its argv — but it builds its probe with `parse_args([])` (`tests/transport/test_process_surface.py:79`), the bare launcher with no subcommand. It measured one entry point and the journal reported the result as a property of the program: `QUEUED.md:106` said "the argv half holds and is measured" and `DECISIONS.md:406` said attach credentials "never appear in argv". Both sentences were written about the acquisition chain, both were true of it, and both were read afterwards as covering every way the program can be started. The audit's own independent static reviewer read one of them and graded R9 as an accepted divergence.

**The fix, and the one design choice inside it worth keeping.** `record`'s positional is now optional and means the endpoint, never the credential; when present it is passed as `override=` to `AttachTarget.from_environment`, which is the same call the live launcher makes, so the two entry points are one code path instead of two that have to be kept in agreement. Resolution moved out of the dial loop into `resolve_record_target`, which returns an endpoint and a credential as separate halves.

The choice worth keeping is that a credential-bearing URL is **refused**, not silently stripped. `AttachTarget.from_url` would have stripped it happily and the recording would have worked. But by the time `argparse` sees the argument the leak has already happened — the value is in the process table and in the shell history — so stripping it preserves the exact habit that leaked it and teaches the operator nothing. The refusal exits 2, names the two routes that do not involve a command line, and tells the operator to treat the value they just passed as exposed. Userinfo (`ws://%5Bredacted%5D@host/api/ws`) is refused on the same terms even though Hermes would never have authenticated it, because what it did do is put a secret in two places it does not belong.

The refusal reproduces nothing it was given — not the value, not the URL, not a fragment of either. Adding a third copy in stderr, which in continuous integration is a log file in a public repository, would be a strange way to warn someone about the first two.

**Generalizable rule.** A guarantee measured at one entry point is a guarantee about that entry point. Before writing "X never happens" in a journal, name the entry points the measurement actually covers and say so in the sentence — and when a shared control (a credential chain, a redaction boundary, an allowlist) lands, audit every existing caller for one that predates it and still has its own door.

### A sweep parametrized over one entry point measures one entry point, no matter how broadly the surrounding prose describes it

**Author.** post-v0.1 conformance audit, DRIFT-03 remediation (plan `docs/plans/2026-08-05-credential-and-bridge-drift-remediation-plan.md`, unit U3)

**Evidence.** `tests/transport/test_process_surface.py`'s R1 (the requirement that a running Talaria's command line never carries a credential) built exactly one probe, from `parse_args([])` — the bare `talaria` launcher, no subcommand. `docs/engineering-journal/QUEUED.md:106` then reported the result as "The argv half holds and is measured," unqualified. `talaria record` is a second, separate entry point into the same process image, and at the time it took its gateway URL — credential included, as `?token=` — as a required positional command-line argument (`talaria/cli.py:68-75`, before the 2026-08-05 credential-and-bridge-drift remediation). Nothing in the sweep ever launched it, so nothing could have caught it. Confirmed by running the command against a dead port with a canary value and reading it back out of `ps -ww -Ao pid,command` from a separate process — the same falsification the sweep itself performs, just done once by hand instead of continuously in the suite.

Three documents repeated the overclaim in different registers: `QUEUED.md` stated the measurement as complete, `docs/engineering-journal/DECISIONS.md:406` generalized "never appear in argv" from the `CredentialProvider` acquisition chain (true) to the whole program (not measured), and `README.md:78` printed the leaking command as the documented way to run `talaria record`. An independent static reviewer read one of the three, took it as settled, and graded the requirement an accepted divergence rather than an open defect.

**Fixed** by parametrizing the sweep over every shipped entry point that can hold a credential — the launcher, `record`, `refresh-credential` — and adding a guard, `test_the_subcommand_set_is_exactly_the_classified_set`, that reads the live subparser choices off `talaria.cli.build_parser` and fails when a subcommand exists that nobody has classified as credential-holding or not. Demonstrated red: a throwaway subcommand added to the parser failed the guard with `unclassified=['throwaway-red-demo']`; removing the subcommand restored green. Both journal entries above are corrected in place to say what is now measured and to record that the earlier wording was an overclaim, rather than being left to quietly become true once `record` was fixed — a true sentence with a false history reads exactly like a true sentence, and the only way to know it once covered a real gap is to have written that down.

**Mechanism.** The sweep's own docstring named its narrow scope accurately — "a running process built by the real launcher" — but the journal entry summarizing it dropped the qualifier "built by the real launcher" and kept only "a running process," which is a claim about the whole program. The gap opened at the point of *summarization*, not at the point of measurement: the test was honest about what it covered, and the sentence describing the test to a future reader was not. This is the same shape as the six remediated earlier in this file — an assertion, or here a claim, that is a consequence of something already established (one probe ran clean) rather than an independent check of the thing actually asserted (every entry point runs clean) — except one level up, in prose rather than in a `assert` statement.

**Generalizable rule.** When a probe, sweep, or test is scoped to one code path, the sentence that reports its result must name that path, every time it is repeated — "the launcher's argv" is a different claim from "argv," and only the narrower one was paid for. And a claim that a sweep covers "every X" is itself a testable claim: pin it with a guard that enumerates the live X (a parser's subcommands, a bridge's methods, a module's public functions) and fails when the enumeration grows past what the sweep or the classification list was told about, rather than leaving completeness to be re-asserted by hand each time something is added.

### A refusal's exit code proves nothing when the fallback path exits the same way

**Author.** code-review gate on the credential-and-bridge-drift remediation (plan `docs/plans/2026-08-05-credential-and-bridge-drift-remediation-plan.md`, gate on U2)

**Evidence.** U2 added the control this whole plan exists to ship: `talaria record` refuses an endpoint carrying a credential and exits 2. It arrived with eight tests. Deleting the refusal outright — replacing its condition with `if False:` — left **seven of the eight still passing**. Only `test_the_record_refusal_names_both_supported_routes`, which asserts on the message text, went red.

**Mechanism, and it is a two-exits-one-code problem.** `run_record_command` returns 2 for two unrelated reasons, which KTD7 chose deliberately: the refusal, and a credential the chain could not supply. Under pytest the chain supplies nothing and has no terminal to prompt on, so it raises `CredentialError` and returns 2 by the *other* route. Every assertion the tests made was satisfied by that route too: the exit code was 2, `run_record` was never reached because the failure happened earlier, and the canary was absent from the message because an unrelated error message does not contain it either. The R6 tests were the worst affected — "the refusal does not echo the credential" is vacuously true of any output that is not the refusal.

The tell was available and unread: the refusal path and the failure path are distinguishable only by what they *say*, and exactly one of the eight tests read that. The `pre_existing` shape here is worth naming too — the fragment gap the same gate found was a missing branch, a thing not written; this was eight things written that did not test what they claimed. The second is harder to see, because the suite is green either way and the count went up.

**Fixed** by giving the refusal a signature the other exit cannot produce — `REFUSAL_SIGNATURE = "refusing to record"` — and asserting it in every refusal test before any other assertion. Re-run of the same deletion now fails 7 of 8, exactly inverting the original result; removing only the fragment branch fails exactly the 2 fragment rows. The one test that still passes under a fully deleted refusal, `test_an_unparseable_record_endpoint_is_refused_rather_than_parsed`, is correct to: it exercises `resolve_endpoint`'s own refusal, a different control.

**Generalizable rule.** When a function has more than one route to the same exit code, an exit-code assertion is not a test of any one of them. Before trusting a test of a new guard, ask what *else* produces the value being asserted, and under a test harness ask it twice — a harness with no credential, no terminal, no network and no config reaches error paths that a real run rarely does, and those paths are exactly the ones that mimic a refusal. The cheap check is mechanical and should be routine for any security control: delete the control, run its tests, and count. If the number that go red is not the number that claim to cover it, the difference is the measure of how much of that suite was decoration.

## 2026-08-04

### Prior art: Qwen Code, a mature terminal agent that answers four of Talaria's open questions in the opposite direction

**Author.** post-v0.1, conformance audit, prior-art survey

**Source.** [QwenLM/qwen-code](https://github.com/QwenLM/qwen-code) — an open-source terminal coding agent, Apache-2.0, TypeScript. Its README states it was originally based on [Google Gemini CLI](https://github.com/google-gemini/gemini-cli) v0.8.2 and stopped syncing with upstream at Qwen Code v0.1, developing independently since. Read at v0.21.5, whose distribution bundles its own user documentation; the paths cited below are that documentation's paths within the upstream repository. It is prior art in ADR-0003's sense — documentation of behaviour, worth reading and not worth translating.

**Why it is worth the shelf space.** Talaria and Qwen Code solve the same problems for the same operator, and Qwen Code has been solving them longer and in public. The overlap is not incidental: an operator-configurable status line driven by a JSON payload, a permission surface that blocks a turn until a human answers, sub-agent display, markdown rendering of agent prose, session management, and a structured event stream that lets a second surface observe and steer a live session. Four of those are places where Talaria has an open question *right now*, and Qwen Code has already picked a side. Its answers are not automatically better — in at least one case Talaria's is the safer one — but each disagreement names the assumption Talaria's side rests on, which is what makes a revisit condition checkable.

**The status line, where the disagreements are sharpest** (`docs/features/status-line.md`). Talaria's status line is command-only: an operator executable, a JSON payload on stdin carrying a version identifier, newline-separated rows, a documented row bound, and ANSI never interpreted (R18, R19, R22). Qwen Code's is the same shape plus four things Talaria does not have.

- **A preset mode with no command at all** — a fixed menu of about sixteen data items (model, git branch, context used and remaining, working directory, session id, run state, version) selected through a dialog and joined with a separator. This is a direct answer to the failure QUEUED carries as a P2: a malformed `status.command` disables Talaria's status line silently with nothing for the operator to read. A preset has no command to malform, so the whole failure mode is absent rather than handled.
- **A `refreshInterval` setting**, documented as being for "data that changes without an Agent state event (clock, quota, uptime)" — the same need behind Talaria's interval default, and a reminder that the interval exists to serve payload-independent data, not to poll the agent.
- **A `respectUserColors` opt-in** that preserves ANSI colour in the command's output instead of applying the footer's own styling. This is the real disagreement. Qwen Code treats the status command's output as trusted because the operator supplied the command; Talaria's R22 treats every byte that reaches the screen as untrusted regardless of who configured its source, and defangs unconditionally. Talaria's side is the defensible one — an operator-supplied command routinely prints bytes the operator did not author, such as a branch name from a fetched remote — but the assumption had never been written down as a choice, only as a rule.
- **A nested payload.** Qwen Code's stdin object nests under `context_window`, `model`, `workspace`, `metrics`, and includes three objects that are present or absent rather than null — `git` only inside a repository, `worktree` only inside one, `vim` only when vim mode is on. That is precisely the payload class Talaria's shape comparison cannot see: `compare_shape` compares the top level only, so a wholly restructured nested payload reads as present (QUEUED P2). Qwen Code's payload is a ready-made adversarial case for that limitation.

Its row budget is also much tighter than Talaria's: one line by default, an optional second, and a third for the mode indicator, with the text truncated to the available width and temporarily overridden by high-priority messages such as exit prompts and vim mode. Talaria's bound is eight rows and it has no notion of a transient override.

**Dual Output, which is Talaria's architecture pointed the other way** (`docs/features/dual-output.md`). Talaria attaches to a Hermes gateway socket and re-renders what it sees. Qwen Code's Dual Output emits a structured JSON event stream *out of* its own terminal UI while continuing to render normally, and pairs it with a reverse channel a second program can write to in order to submit prompts and answer tool-permission requests as if a human were at the keyboard. Two of its stated conclusions match Talaria's independently:

- The structured stream, not the screen, is the canonical transcript — the documentation's phrasing is that history is captured verbatim so an external surface has a machine-readable record "without parsing ANSI". This is the same conclusion behind Talaria's recorder and R3's byte-identical replay comparison, reached from the emitting side rather than the receiving side.
- On approval prompts appearing in two places at once, its rule is that whoever answers first wins. Talaria has not faced this yet because only one client has ever attached, but it will the moment a second dashboard joins a session — and Talaria's prompt keying is exactly where that lands, since `approval.request` carries no request id and Talaria synthesises a counting key per session. A counting key is stable for one observer and is not obviously stable for two.

**Graduated approval modes, a question Talaria has not asked** (`docs/features/approval-mode.md`). Qwen Code has five standing permission postures — plan (read-only), ask, auto-edit, auto (a classifier decides), and yolo — cycled with a keystroke and displayed in the status bar. Talaria has five *prompt kinds* and no standing posture at all: every blocking request is answered individually, every time. The two fives are unrelated, and the distinction is worth keeping straight when reading its documentation.

**Generalizable rule.** When a mature implementation of the same problem disagrees with a decision that is already settled here, record the disagreement even when the decision stands. A settled rule states what is done; the disagreement states what it rests on. "ANSI is never interpreted" survives contact with `respectUserColors` unchanged, but only after answering *why* — because trust in the configurer is not trust in the bytes — and that answer, unlike the rule, has a condition under which it could stop being true.

### The compatibility check verified the fallback route and not the one commands actually take

**Author.** post-v0.1, conformance audit, first pass

**Evidence.** `talaria/domain/compat.py` pinned seventeen gateway methods and `slash.exec` was not among them — while `talaria/domain/commands.py:54-66` sends every ordinary catalogue command over `slash.exec` and reaches `command.dispatch` only for what that handler refuses. The seventeen included the fallback and not the primary. Talaria's own frame logs settled that this was live behaviour rather than a reading of the source: across seventeen recordings from 2026-08-04, Talaria called `slash.exec` ten times against a real Hermes dashboard and was answered ten times with no error. Fixed by pinning the entry (evidence-only, `tui_gateway/methods_tools.py:1073-1211` at `7f4d15515`, request `{session_id, command}`, reply `{output}` plus a conditional `warning`) and by `tests/domain/test_compat_coverage.py`, which fails on the pre-fix tree naming `talaria/domain/commands.py::SLASH_EXEC_METHOD`.

**Mechanism.** R34's promise is that a missing required method is *named* and blocks the daily-driver verdict. The check keeps that promise by iterating `COMPAT_BASELINE`, so its reach is exactly the baseline's contents: a method absent from the list is not reported missing, it is not reported at all. Startup would have announced daily-driver ready against a gateway that had renamed or dropped `slash.exec`, and the failure would have surfaced on the first slash command an operator typed. Every existing test shared the blind spot for the same reason — `EXPECTED_PROBE_SET`, `FORBIDDEN_AT_STARTUP` and the report's own "unverified at runtime" count are all derived from the baseline, so a method missing from it is missing from its tests too and the suite stays green.

**Why a recording found what a thousand tests could not.** The tests reason over what the client *declares*; the frame log records what it *did*. Those two disagree exactly when a declaration is missing, which is the one case the declaration-derived tests cannot represent. Nothing about the gap was subtle once the two were put side by side — the method appears ten times in traffic and zero times in the baseline — but no artifact in the repository held both facts until the corpus was read as evidence rather than kept as replay input.

**Generalizable rule.** A completeness check is only as complete as its list, so the list needs a check of its own, and that check has to draw on a source the list does not control. Here the independent source is the code's own `*_METHOD` constants, read by parsing rather than importing. A scan like that is worth having only with a falsifiability control beside it: a scan that silently matches nothing satisfies its assertions forever, and that failure looks exactly like success.

### R3's evidence method could not have passed, and the reason was a line nobody thought of as content

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** R3 — "the operator can submit a prompt and watch the response stream into the transcript" — was carried as unmet because no Hermes gateway had ever been attached. It has now been attached repeatedly: a dashboard on loopback, `talaria --record`, a prompt submitted, the reply streamed to completion. The comparison the repo itself specifies for R3 (`talaria/cli.py`: "one live turn streamed to completion and its transcript compared against a replay of the same frames") now passes on a 32-frame recording — three live rows, three replayed lines, byte-identical, `interface_shows_everything` true, corpus cited by digest and count under R29.

**Mechanism, and why the comparison could not have passed before.** The first attempt compared a live screen against a replay and reported zero differences, which was true and meaningless: the pane had scrolled, so the rows compared happened to exclude the operator's own line — and that line was exactly the one a replay could not produce. `record_submission` writes it locally at submit time because the gateway never echoes a prompt back as an event, and a replay never submits anything. `TalariaApp.ingest` then discarded every outbound frame on the reasoning that a request is not a description of what the session became. Correct for the *response* to a request; wrong for this one, whose params carry text that exists nowhere else. So a replay of a real session rebuilt the agent's half of the conversation and left out the question it was answering — and under R30 ("drives the entire interface from a frame log") that is an interface driven to a visibly incomplete state.

**The fix is mode-scoped, and the constraint is the interesting half.** In replay mode a recorded `prompt.submit` now becomes the operator's line. In live mode it must not, because the local write has already happened and folding the frame as well would print the message twice — which reads as a message that was genuinely sent twice, a worse defect than the one being fixed. Both directions are pinned: removing the app branch fails the replay test, and making it unconditional fails the live test.

**Generalizable rule.** A verification that passes is not evidence until you can say what it would have caught. This one compared whatever happened to be on screen, so its scope was set by a scroll position rather than by the claim — and the single row it omitted was the row the system could not produce. When a comparison's inputs are captured rather than constructed, check that the capture covers the thing most likely to be missing, and prefer a case small enough to fit entirely in view over a realistic one that does not.

### A gating verdict is a snapshot with no inbound link, so the work that clears its own blockers cannot re-open it

**Author.** restating the v0.1 daily-driver verdict, closing DRIFT-04 in [the conformance audit's finding register](../analysis/2026-08-05-conformance-audit-drift-findings.md)

**Evidence.** `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md` named, on 2026-08-02, exactly the two conditions that would change its verdict: one real Hermes gateway attach (R2) and one real conversational turn streamed to completion (R3). Both happened on 2026-08-04, and the second was even recorded correctly at the time — the entry directly above this one already logged R3 as done, verified by a byte-identical replay comparison. The verdict document itself still graded both rows `unmet` a full day later, giving reasons ("no gateway has answered", "nothing was submitted") that a `grep` of the very recordings it was gating against would have disproved in minutes.

**Mechanism.** Nothing in the repository treats "a condition named in document X has been met" as an event that triggers a look back at document X. The live-attach work landed in the correct place for *forward-looking* record-keeping — a `LEARNINGS.md` entry describing what happened — but a `LEARNINGS.md` entry is written once and read by scrolling, not searched for its consequences on other documents. The verdict is dated and reads like a snapshot; nothing about writing the correct entry in one file updates the stale sentence in the other, and no CI check or convention closes that loop. This is not particular to this verdict — it is a property of any document that (a) states a conclusion, (b) names the specific facts that would change it, and (c) is not itself re-read every time related work lands.

**The direction of the resulting error is the reason it went unnoticed for a day.** DRIFT-04 was an *under*-claim — the document was more pessimistic than the evidence supported — which cannot mislead anyone into relying on something unproven. An over-claim (the shape DRIFT-03 was) gets noticed because someone trusts it and is burned; an under-claim just sits there being needlessly conservative, and nothing forces a second look.

**Generalizable rule.** A document that names the specific conditions under which its own verdict would change is making a promise it cannot keep unaddressed: something has to point *back* at it from the work that satisfies those conditions, or the verdict silently outlives the facts it rests on.

**Closed 2026-08-06, and neither of the two candidate fixes was the answer on its own.** This was filed as a deferred general problem because the project had no convention for choosing between a backlink convention and a periodic re-read sweep. The choice, recorded in [`DECISIONS.md`](DECISIONS.md), is that the backlink is the *notation* and a test is the *mechanism*: a gating document declares its blocking conditions in a fenced `gate` block, and `tests/docs/test_gating_documents.py` holds the block to the evidence table it summarizes. A convention alone would have depended on the same act of remembering that failed here; see the 2026-08-06 entry "The check that was supposed to catch an inverted verdict passed when the verdict was inverted" for what building it turned up.

### Fixing a stale document broke the citations pointing at it, in the entry certifying the fix

**Author.** the pre-PR code-review gate on the DRIFT-04 restatement, 2026-08-05

**Evidence.** The restatement rewrote `docs/analysis/2026-08-02-v0-1-daily-driver-verdict.md` and moved its content by roughly two hundred lines. The finding register's DRIFT-04 entry cited that document by line number in five places, and the same commit that rewrote the verdict also rewrote the register entry — carrying the old numbers forward unchanged. Verified by reading each: `:85` had pointed at the R2 row and landed on row 6a; `:86` had pointed at R3 and landed on row 7; `:428` had pointed at the NOT READY heading and landed on the restatement preamble. One was worse than a dangling pointer — "`:443-472` names **five** items, not two" is present tense, so it did not merely fail to resolve, it asserted something false about the current file. A citation of `talaria/ui/app.py:1839` had the same fault, the corrected docstring having moved to `:1845`.

**Mechanism.** A line number is a coordinate in a file's current layout, not a name for anything in it. It stays correct only while nothing above it changes, which makes it precisely the wrong way for document A to refer to document B when A cannot see B's edits. The failure is silent in both directions: the rewrite has no idea anyone was pointing at those lines, and the pointer has no way to notice it now lands somewhere else. Nothing in the tests or the linters can see it either, because both files are prose.

**The part worth keeping.** The restated verdict itself was clean — it cited its own rows by row number throughout and introduced no self-referential line numbers, which is why the defect appeared only in the register. The same writer got it right inside the document and wrong across documents, so this is not carelessness; it is that the stable-anchor habit had not been generalized past the file being edited.

**Generalizable rule.** Cite by a name the target controls — a section heading, a table row, a function or test name — never by line number, whenever the citation lives outside the file it points at. Line numbers are acceptable only within a file that is edited as a unit, or as an explicitly dated snapshot that is not expected to resolve later. This one is sharper than it looks given where it was found: the change it nearly shipped in was a change whose entire purpose was correcting a document whose claims had outlived the facts, and it would have reproduced that exact defect one level out, inside the entry certifying the fix. See [`DECISIONS.md`](DECISIONS.md) for the corpus-label decision from the same work, which turns on the same idea — a reference has to carry enough to be re-derived without the prose around it.

### A security control stated as a property of characters was really a property of pictures, and only the second version can be tested

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** Agent prose arrived on screen as `⚠� check the lock file` — the warning sign, then a replacement character. `defang`'s table covered U+FE00–U+FE0F, so VARIATION SELECTOR-16 was marked and every emoji that asks for its coloured form was split. Narrowed to exempt U+FE0E and U+FE0F; verified live, where a reply came back reading `Status ✅ done, ⚠️ warning, ℹ️ note, family 👨�👩�👧` — the three presentation-selector emoji whole, the ZWJ family still marked, which is the intended split.

**Mechanism.** The table had been described as "characters that change what a terminal draws without drawing anything themselves", and the second clause did the selecting. That reading admits the presentation selectors, because they do draw nothing themselves. But the control exists so that an approved *picture* identifies the bytes that run, and under that purpose the criterion is "draws nothing **and leaves the picture the same**" — which admits U+200D (`rm` and `r<ZWJ>m` are one picture) and excludes U+FE0F (`⚠` is one cell, `⚠️` is two). The restatement is not a loosening dressed up; it is the criterion the rest of the table already satisfies, made explicit enough to exclude something.

**And the restated version is measurable, where the original was not.** "Changes what a terminal draws without drawing anything itself" cannot be checked in a test — there is no way to ask a string whether it is sneaky. "Renders at a different width than the character alone" can: `cell_len("⚠") != cell_len("⚠️")` is now an assertion, and it fails if a Rich or terminal change ever collapses the two, which is exactly the condition under which the exemption should be withdrawn. The same measurement is what killed the wider version of the change — `cell_len("r<ZWJ>m")` returns 1 where a terminal draws 2, so exempting the joiner would have desynchronised `wrap_command`'s column arithmetic from the screen.

**Generalizable rule.** When a security control's stated criterion is a property of the *input* ("these characters are invisible"), check it against the property of the *outcome* it exists to protect ("no two inputs may look alike"). The two agree on most cases and disagree exactly at the edge you are being asked about — and the outcome version usually turns out to be measurable, which converts a judgment call into a test that will fail when the judgment stops holding.

### Two event names that mean the same English word carried opposite things, and reading only the client is what hid it

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** The reasoning line on screen read `· (◐) indexing...The user wants me to reply with exactly a specific string`. The recording of that turn (`2026-08-04T18-38-10-881Z.jsonl`, frames 21-25) shows why: `thinking.delta` carried `(◐) indexing...`, then an empty `thinking.delta` to retire it, then fifteen `reasoning.delta` frames carrying the actual reasoning. `talaria/domain/state.py` routed both event types to `_on_reasoning_delta`, which appends, and which ignored the empty frame because it ignored every falsy text. Fixed with a separate `_on_thinking_delta` writing a replaceable `SessionState.thinking_notice`, surfaced on the activity line; pinned by `tests/domain/test_thinking_status.py`, whose defect tests were watched to fail against the pre-fix tree with the operator's own line in the assertion output.

**Mechanism.** Hermes names the two channels almost identically and uses them for opposite things. `thinking.delta` is the *spinner*: `run_agent._emit_wait_notice` writes it so a long provider stall says what it is waiting on, and the docstring at `run_agent.py:1047` states the contract outright — the callback "is bridged to the `thinking.delta` event, which both render as the live spinner/status line". The model's actual thinking never touches it; it reaches the client through `agent._fire_reasoning_delta` (`chat_completion_helpers.py:3629-3633`) as `reasoning.delta`. Hermes's own TUI does feed `thinking.delta` into its reasoning buffer as well, which is what a reading of the client alone shows — but Hermes gates reasoning *display* on a setting that is off by default, so the spinner text almost never surfaces there. Talaria removed that gate deliberately for R6, and removing it is what turned a latent quirk into a visible one.

**The visible line was the mild half.** `reasoning.available` delivers the complete reasoning block and declines to overwrite deltas that already built one — correct, or the block would duplicate what is on screen. A spinner sitting in the delta buffer is indistinguishable from that, so the guard fired and the whole block was discarded. Confirmed on a live turn after the fix was written (`2026-08-04T19-00-12-373Z.jsonl`): `thinking.delta` sent `(▶) optimizing...` at frame 20 and `reasoning.available` sent the reasoning at frame 26. Replayed against the pre-fix tree, the transcript's only reasoning entry is `(▶) optimizing...` and the model's reasoning is gone — content loss, which is exactly what R6 forbids. A prefix on screen is a cosmetic complaint; the same bug one branch over was silently deleting the thing the requirement protects.

**Generalizable rule.** When a protocol has two events whose names are synonyms in English, do not infer their contract from how one client happens to handle them — find the server-side emitter and read what writes each one. A client's handling can be wrong, can be historical, or can be invisible behind a display setting that hides the disagreement. And when a channel that was being *dropped* starts being *kept*, re-examine every guard that treats "we already have some of this" as a reason to refuse more: un-gating an input does not just add content, it changes what every downstream emptiness check is looking at.

### The framework's answer for "where does focus go now" was a widget that accepts the caret and discards every key

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** Mid-session Talaria stopped accepting typed text. The app was demonstrably alive — `ctrl+c` rendered its quit toast and `escape` dismissed it — and the composer still showed its placeholder, because a composer with no text always does. A fresh launch accepted text immediately, so the transport was not at fault. Reproduced headlessly in three ways, each printing `app.screen.focused` after the event: answering a `clarify` prompt (keyboard only), answering an approval by clicking a button, and letting a sub-agent finish while its row held the caret. The first two left focus on `PromptRegion#prompts` and the third left it on an `AgentRow` reporting `focusable=False, in_chain=False`; in all three a subsequent keypress left `app.composer.text == ''`. Fixed by `talaria/ui/focus.py` (`CaretReleased`, `holds_caret`) with `TalariaApp.on_caret_released` returning the caret to the composer; pinned by `tests/ui/test_focus_returns.py`, whose four defect tests were watched to fail against the pre-fix tree.

**Mechanism.** Two distinct paths, one symptom. When a widget is *removed*, Textual's `Screen._reset_focus` hands the caret to the neighbouring entry in the focus chain — and the neighbour above every control Talaria mounts is the scrollable region containing it. Both `PromptRegion` and `TranscriptPane` are `VerticalScroll`, which sets `can_focus = True` so arrow keys scroll it, so the region accepts the caret and then silently drops every printable key. When a widget instead stops being *focusable* without being removed — `AgentRow.bind_row` flips `can_focus` to `False` the moment a child reaches a terminal status — Textual does nothing at all, because `_reset_focus` is only reached from `App._prune`. The row keeps the caret, drops out of the focus chain, and eats keys. Nothing in the interface could report either state: the app answers `ctrl+c` throughout because those bindings are `priority` and never needed the caret, and the composer deliberately has no focus-dependent border (a focus-styled border made the layout jump two rows, `talaria/ui/composer.py:181-189`).

**A terminal screenshot is a cache, and it produced a confident wrong diagnosis.** Verifying live, `herdr pane send-text` appeared to do nothing: the composer kept showing its placeholder across repeated reads. Counting how many `tab` presses it took before typed text showed up gave a focus position, and that position implied `set_focus(None)` — a specific, plausible, entirely fabricated failure. The text had in fact landed on the first attempt; the pane had not repainted, so every read returned the same stale rows. The next keypress flushed it and the composer read `typing worksa` — both inputs, in order. Settled by adding a temporary trace of `screen.focused` on every render pass: across 471 renders the caret was only ever the composer or a sub-agent row, and **never `None`**. The same trace caught the real fix working (`caret-released-handled focused=AgentRow(focusable=False)`, composer on the next render).

**Generalizable rule.** A framework's default for "the focused widget went away" is a layout answer, not an intent answer — it picks a *neighbour*, and only your app knows which widget the operator was reaching for. Wherever you remove a control or revoke its focusability, decide where the caret goes; and prefer an event at those transitions over a clamp in the render pass, which would drag the caret back from anywhere the operator deliberately put it. Assert the operator's question, not the framework's: `app.screen.focused` is the wrong thing to test, because it passes for a widget that holds the caret and discards every key. Press keys and read the editor. And when the only instrument is a screen scrape of a full-screen terminal app, treat a *negative* reading as unverified until a second, independent instrument agrees — a captured screen is a cache, it goes stale silently, and it fails in the direction that looks like evidence. Concretely, for a Textual app on the alternate screen, `herdr pane read --source visible` returned stale rows for minutes at a time while `--source recent-unwrapped` was current; the same text was absent from one and present in the other in the same second.

### The reported bug was the specification, and the real hazard was in the fix nobody had asked to be careful about

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** "Markdown is not rendering" was carried on the defect list from live testing. It is not a defect: R6 says so in one sentence (`docs/brainstorms/2026-08-02-talaria-v0-1-prototype-requirements.md:121`), `talaria/domain/projection.py` repeats it in a comment beside the speaker prefixes, and `tests/domain/test_projection.py::test_every_transcript_entry_survives_into_the_line_buffer` enforces the half of R6 that *is* an obligation. A live sample confirmed the specified behaviour was working: heading, bold, code span, bullets, and a fenced Python block all arrived intact with their syntax literal. The item was reported back as a requirement change rather than fixed as a bug, and the operator chose the scope — inline now, block level queued.

**Mechanism, and where the real risk turned out to be.** Implementing inline emphasis is trivial; implementing it without corrupting text is not. `__init__.py` and `**kwargs` are *valid CommonMark emphasis*, so a faithful renderer turns a Python dunder into a bold `init` and a keyword-arguments signature into bold prose. On a client whose stated posture is that the rendered path is the executed path, that is a worse defect than the asterisks it removes — and it arrives disguised as correctness, because the parser is doing exactly what the spec says. Two things contained it: dropping underscore emphasis entirely, and taking only the whitespace clauses of CommonMark's flanking rules, which is what leaves `def handler(*args, **kwargs)` and `2 * 3 * 4` alone. Both are pinned by `tests/ui/test_markdown.py::UNTOUCHED`, and both were confirmed on a live gateway in the same reply that rendered `**Judgment**` bold and `` `concise` `` in cyan.

**A second-order effect worth the note.** Rendering shortens a line, so the pane's text and the projection's text stopped being the same string — and `interface_shows_everything` in `talaria/replay/gate.py`, the check that proves the conversation is actually on screen, compares them position by position. Left alone it would have reported content loss on every styled reply. Resolved by having each line widget carry the projection line it was built from (`TranscriptLine.source`), so `rendered_lines` still answers "which content is the pane holding" and a new `drawn_lines` answers "what does the terminal paint". Two questions that were one string before the feature, and are two after it.

**Generalizable rule.** Check a reported bug against the requirement before fixing it — a defect list carried across sessions accumulates items that are specification, and "fixing" one silently changes a settled decision without the decision being made. Then, when a rendering feature is approved, ask what the transform does to text that only *looks* like markup: the failure that matters is not the construct that fails to render, it is the identifier that renders when it should not have. And when a presentation layer starts changing text, find every check that compares the rendered thing to the source thing before shipping — those checks do not fail loudly on a presentation change, they fail as a false report about content.

### A re-encoded constant carried Hermes's number and dropped the reason for it

**Author.** post-v0.1, second operator session against a live gateway

**Evidence.** A live `status.update` arrived reading `⚠️  Context file AGENTS.md TRUNCATED: 74668 chars exceeds limit of 65280 — trim the file, pin a larger context_file_max_chars, or use a larger-context model!` — 157 characters. `SYSTEM_LINE_CLIP = 120` cut it to `…pin a larger context_file_max_` plus an ellipsis, discarding `chars, or use a larger-context model!`. The clip landed **mid-identifier**, so the setting the warning named could not even be copied. Read from the recording rather than the screen, so the cut is attributable to the clip and not to terminal wrapping. The same bound had already truncated a handshake failure to `handshake rejected with HTTP 500 (server rejected Web…` while that failure was being diagnosed. Fixed by splitting one constant into `DETAIL_LINE_CLIP` (120) and `TRANSCRIPT_LINE_CLIP` (2000) in `talaria/domain/normalize.py`; pinned by `tests/domain/test_normalize.py::test_a_gateway_warning_reaches_the_transcript_with_its_remedy_intact`, watched to fail against the old bound with exactly the observed cut.

**Mechanism.** The constant's own comment recorded the error in plain sight: *"Hermes clips a `gateway.stderr` line to 120 characters … so a runaway line cannot own the activity area. Re-encoded for every system line, since the same argument applies to any gateway-authored text."* The first sentence is accurate and the second does not follow from it. Hermes's two 120-char clips are both scoped to `gateway.stderr` and both feed a **one-row activity region** — the second site says so outright, *"to match the 120-char clip used for `gateway.stderr` activity entries"* — and Hermes's `status.update` handler passes `p.text` to `pushActivity` with no `slice` at all. So the bound was never about the text being gateway-authored; it was about the height of the region receiving it. Talaria's transcript scrolls, which is precisely the property that makes the original argument inapplicable. The number was re-encoded faithfully and the justification was widened in the same breath, which is how a correct citation ends up supporting a claim its source does not make.

**Generalizable rule.** When re-encoding a bound from another system, carry its *scope* with its value — which inputs it applies to and which region it protects — and re-derive it for the local surface rather than generalizing from "the same argument applies". A truncation is also a content decision, not only a layout one: whatever it cuts is a claim about what the reader does not need, and the remedy is the half of a diagnostic that a length-based cut takes first.

### A nine-day-old process failed against source that was correct on disk

**Author.** post-v0.1, second operator session — diagnosis, not a Talaria code change

**Evidence.** Four of five Hermes dashboards refused Talaria's WebSocket handshake with HTTP 500 while a fifth accepted it. Dashboard stderr gave `ImportError: cannot import name 'DEFAULT_INDICATOR_STYLE' from 'hermes_constants'` at `tui_gateway/server.py:26`. The constant **exists** in the checked-out source. The four failing dashboards were launchd jobs started Jul 26 19:52; the constant landed Aug 3 14:42 in commit `0845232d7`. Each held a `hermes_constants` module imported nine days earlier and satisfied a *lazy* import from today's `server.py` against it. `launchctl kickstart -k gui/$(id -u)/ai.hermes.<profile>.labyrinth` on each returned all five to HTTP 101.

**Mechanism.** Long-lived processes make "the code" ambiguous — there is the code on disk and the code in memory, and a lazy import is the seam where a process can hold both at once and disagree with itself. Hermes's own terminal UI cannot reach this state because it does not dial a gateway, it spawns one per launch (`ui-tui/src/gatewayClient.ts:356`); Talaria dials a dashboard it did not start, so by [ADR-0001](../../platform-specs/04-architecture/adrs/0001-talaria-is-a-standalone-client.md) it inherits that process's age. Reading the repository would have proved the constant present and concluded, wrongly, that the error was impossible.

**Generalizable rule.** When a running service contradicts its own source, compare *process start time* against the commit that introduced the symbol before doubting either. And a client that inherits a service's lifetime inherits its staleness: what it owes the operator is not a proxied status code but the age and identity of what it dialled.

### The first real launch failed on the one interaction no test could have had — asking a human a question

**Author.** post-v0.1, first operator attach against a live Hermes gateway

**Evidence.** The first `talaria --record` against a real gateway appeared to hang on "connecting to gateway" and went half-deaf to typing. It was not a network problem: the process had **no TCP socket open at all**, the frame log's header recorded `ws://127.0.0.1:9119/api/ws` with no token, and a `sample` of the process showed a thread parked in a `read()` syscall. The credential chain (`talaria/transport/credentials.py`) had fallen through all four non-interactive levels — no `HERMES_DASHBOARD_SESSION_TOKEN`, no token in the URL, no `~/.talaria/credentials`, nothing remembered — and reached level 5, `getpass.getpass()`. That call happens inside the dial; the dial happens in `on_mount`; `on_mount` runs inside a Textual app that already owns the screen and is reading stdin. The prompt was painted where nothing could show it and blocked a worker thread on a read racing the UI's input driver.

**Mechanism.** KTD11 puts credential acquisition inside the dial for a good reason — a gated `?ticket=` must be minted fresh on every reconnect — and that reasoning is about *frequency*, which is orthogonal to *when the first one happens*. Every test in the repository supplies the credential from an environment mapping, a file, or an injected prompt double, so the suite exercised all five levels and could never once observe that level 5 needs a terminal a running TUI has already taken. The defect lived in the seam between two correct components, and the only witness able to see it was an operator at a real terminal.

**Generalizable rule.** A test double for a human is not a human. Any code path whose contract is "ask the operator" is untested by construction, however green the branch coverage: what is being asserted is the answer, never the asking. Locate every such path and pin its *ordering* against the thing that owns the terminal — priming before the interface starts, and sealing the prompt afterwards, are both assertions about sequence, which is the one property the doubles were silent about.

### The secure route lost to the insecure one on ergonomics, so the fix was ergonomic

**Author.** post-v0.1, after the first operator attach

**Evidence.** R1 asks that a running Talaria's environment carry no credential, and that half cannot hold when the token arrives through `HERMES_DASHBOARD_SESSION_TOKEN`: the kernel snapshots the environment at `exec` and serves it for the process's life. The mitigation — a `0600` file at `<config_dir>/credentials` — existed, was measured, and was still the route nobody used, because Hermes mints the dashboard session token with `secrets.token_urlsafe(32)` at server start and holds it in memory only (`hermes_cli/web_server.py:300`). Every dashboard restart therefore invalidated the file, and refreshing it meant reading the token out of the served page by hand and pasting it at a shell prompt — into shell history, on the way to a file whose whole purpose was keeping it off the process surface. `talaria refresh-credential` now does it in one command that prints nothing secret.

**Mechanism.** The insecure option was not winning because operators disagreed about the risk. It was winning because it was the one that survived a restart without work. A security control whose recurring cost is higher than the alternative's is a control that degrades to advice, and advice loses to a working shortcut every time — especially under the conditions where it matters most, which are the tired, unattended, restart-at-midnight ones.

**Generalizable rule.** When the documented-safe path keeps losing to the unsafe one, measure the *recurring* cost of each, not the one-time setup. If the safe path costs something every restart and the unsafe one costs nothing, the fix is to build the missing tool, not to write a firmer warning. Then say so in the queued decision, because "we removed the practical objection" is a real change to a trade-off that was previously balanced.

### `getpass` does not fail when it cannot hide input — it warns and echoes

**Author.** post-v0.1, found while verifying the fix above

**Evidence.** Running the launcher with no credential and no controlling terminal printed `GetPassWarning: Can not control echo on the terminal`, then `Warning: Password input may be echoed`, then prompted anyway. `getpass.getpass` falls back to `fallback_getpass`, which reads through plain `input()`. On an unattended launch with a token on stdin, that writes the credential into the launching process's scrollback and logs — the exact surface R9 exists to keep it off. Now refused outright via `_has_controlling_terminal()`, which raises `EOFError` and becomes the existing `CredentialError` naming both non-interactive routes.

**Mechanism.** The standard library treats "hide this input" as best-effort and degrades to a visible read rather than failing. That is a defensible default for a password an interactive user retypes; it is the wrong default for a credential a supervisor pipes in, because the degradation is silent to everything except a warning nobody reads.

**Generalizable rule.** When a library's failure mode is "warn and continue" and the thing being continued with is a secret, the warning is not the safeguard — check the precondition yourself and refuse. Then assert the dangerous call was *not reached*, not merely that the operation failed: the first version of this test asserted only that a `CredentialError` was raised, and passed identically with the guard deleted, because pytest's captured stdin makes the fallback fail anyway. A test that cannot tell the guarded path from the unguarded one is evidence about neither.

## 2026-08-03

### Two intermittent failures, same week, opposite causes — which is why neither was guessed at

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), found by CI

**Evidence.** `test_teardown_stops_a_status_child_this_app_does_not_own` and `test_a_card_mounting_into_a_full_region_is_still_recomputed` both failed intermittently on GitHub runners and neither reproduced locally. They look identical from the outside — a slow machine, a timing-sensitive UI-adjacent test, a green developer machine. The first was a **real R36 process leak** in shipped code. The second was a **test sampling one refresh cycle too early** against correct code. The same diagnostic settled both: stop re-running, find the window in the source, and make it deterministic. For the leak, widening the window with `await asyncio.sleep(0.5)` turned a 1-in-13 failure into a 13-in-13 one. For the geometry test, counting the deferrals — two chained `call_after_refresh` calls against a helper that pumps two refresh cycles — showed a margin with no slack, and instrumenting it showed the marking always *does* land.

**Mechanism.** "Flaky test" is a description of a symptom and it silently proposes a cause. Both of these were timing-sensitive; only one was a defect. The tell is not the failure rate, it is what the code does in the window: `aclose` read a field that had not been written yet and concluded there was nothing to clean up, which is wrong at any speed and merely improbable at speed. The prompt test asserted a specific number of refresh cycles, which was never the behaviour under test.

**Generalizable rule.** Never let "it's flaky" stand as the diagnosis. Find the window in the source, widen it deliberately, and see which way it breaks — a real defect becomes deterministic, and a sampling problem stays green with the assertion given more room. Fixing before that measurement is a coin flip between hiding a bug and hardening a test.

### A child is alive before the parent has recorded it, so teardown found nothing to kill

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), found by CI

**Evidence.** `python-check (3.13)` failed on the pull request carrying U10, on a **documentation-only commit**, with `tests/ui/test_teardown.py::test_teardown_stops_a_status_child_this_app_does_not_own` reporting a status child alive after teardown. Not reproducible locally: 12 runs of that test alone and 3 full-suite runs on Python 3.13 all passed. Reproduced deterministically instead, by inserting `await asyncio.sleep(0.5)` between the spawn returning and `self._process = process` — the test then failed every time, on the same assertion, with the same message. Fixed by having `aclose()` wait on a new `_spawn_settled` event; with the fix in place and the artificial half-second window still widened, the test passes. Pinned deterministically by `tests/status/test_process_contract.py::test_aclose_sweeps_a_child_whose_spawn_has_not_been_recorded_yet`, watched to fail with only the wait removed.

**Mechanism.** `asyncio.create_subprocess_exec` forks and execs the child and *then keeps awaiting* while the subprocess transport is wired up. Throughout that tail the child is running — in this case far enough to write its own pid to a file — while the parent is still suspended inside the `await`, so `StatusRunner._process` is still `None`. Because the parent is suspended, other coroutines run: a teardown landing in that window read `self._process is None`, concluded there was no child to kill, and returned. The child leaked. Cancellation could not save it either, since the `finally` that sweeps the group is inside a `try` that begins *after* the spawn, so a spawn interrupted before recording has no sweep at all. The window is real but short, which is exactly why it passed thirteen local full runs and appeared only on a slower CI runner.

**Generalizable rule.** Between "a resource exists" and "the program has recorded that it exists" there is a window, and it is wide open precisely because the recording step sits after an `await`. Any teardown that decides from a `None` — *no handle, so nothing to clean up* — is wrong in that window; it must wait for the acquisition to settle rather than read a field that has not been written yet.

### Two of the daily-driver verdict's weakest rows were weak only because nobody had pushed

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), commit verification

**Evidence.** The verdict document shipped with row 12 marked *measured on macOS only* — "the reader has a `/proc` branch for Linux and it has never executed" — and row 14 marked *CI job declared, not observed*, both filed as real gaps, one of them a P2 in `QUEUED.md`. Pushing the branch and opening its pull request ran seven checks in about two and a half minutes and closed both. `python-check-linux` executed all five process-surface tests on `ubuntu-latest` under Python 3.12 and 3.13, all passing, so `/proc/<pid>/cmdline` and `/proc/<pid>/environ` have now been read against a real process; the `install` job passed on both versions. The same run also put all fourteen pseudo-terminal teardown tests through Linux with no skips.

**Mechanism.** The work was deliberately left uncommitted through build, two adversarial reviews and a fix pass, which is right — but CI is a measurement instrument that only reads when work is pushed, so every claim depending on it stayed unmeasured for the whole unit and got written up as a limitation of the *build* rather than of the *process*. Nobody was wrong; the evidence was simply on the other side of a `git push`. It is worth noticing that the Linux job carries `continue-on-error: true`, so a green tick alone would have proved nothing — the job's own output had to be read line by line, which is what the queued item had asked for.

**Generalizable rule.** Before writing "this has never been measured" into a verdict, ask which of the unmeasured things a push would measure — CI is usually the cheapest instrument available and it is easy to forget it is switched off while a branch sits local.

### A fire-and-forget task that dies leaves an interface that looks perfectly healthy — and there were three of them, not one

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** U10 fixed exactly this defect in `TalariaApp._pump`, wrote it up, and shipped the same defect one function away in `begin_live_startup` and `fetch_catalog`. Measured on the real app with a dispatcher whose `call` raises: the startup task finished with a `RuntimeError`, `app.return_code` was `None`, `app.compat` was `None`, `_startup_done` was `False`, the transcript contained no line mentioning any failure, and the app kept running. asyncio printed `Task exception was never retrieved` to stderr, which under a full-screen Textual application goes somewhere nobody is looking. The client was connected, had never run its compatibility check, had never opened a session, and said nothing. Fixed with one shared supervisor, `TalariaApp._supervise`, which reports the failure into the transcript and exits 70; pinned by `tests/transport/test_session_startup.py::test_a_startup_sequence_that_raises_is_named_and_brings_the_app_down` and `::test_a_catalogue_fetch_that_raises_is_named_too`, mutated separately because one fix with two call sites is two mutations (the shared-path rule).

**Mechanism.** `asyncio.create_task` returns a future, and an exception inside the coroutine is stored on that future rather than raised anywhere. If nobody calls `result()` or `exception()` the exception surfaces only in asyncio's garbage-collection warning, on stderr. Every one of these three tasks is held in an attribute and awaited by nothing outside teardown, so all three had the same shape. The reason it was fixed in one and missed in two is that `_pump` failed *visibly* during development — the pseudo-terminal test hung to its timeout — while the other two fail invisibly by construction, which is the whole point.

**Generalizable rule.** After fixing a defect, grep for the *construct* rather than the symptom: every `create_task` whose result nobody awaits is the same bug, and the copies that were never noticed are the ones that fail silently.

### A test whose docstring names four things and collects three is worse than a test that names three

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** `tests/ui/test_teardown.py::test_teardown_stops_every_task_talaria_started` opened "The pump, the status loop, the catalogue fetch and the startup sequence." Its task list was `(_pump_task, _status_task, _catalog_task)`. The app it built was given no `StartupSelection`, so `begin_live_startup` returned at its first guard and `_startup_task` was permanently `None` — meaning removing `self._startup_task` from `shutdown_sources`' cancel set left the entire suite green. Three other lines were unpinned the same way and each survived deletion with 858 tests still passing: `status_runner=` in `build_live_app`, `status_interval=` beside it, and `return app.return_code or 0` in `run_live`. All four now have tests, each watched to fail with the line removed.

**Mechanism.** Two separate mistakes reinforce each other. A `for … if task is not None` filter silently accepts a `None`, so a task that never started reads as a task that started and finished. And a docstring is the only place the *intent* is written down, so once it overstates the collection nobody re-derives what is actually covered. The filter now collects by name into a dict and asserts none is missing, so a task that fails to start is a failure rather than a shrug.

**Generalizable rule.** When a test collects a set of things, assert the set is the size you meant — a filter that drops absent members converts "this never ran" into "this passed".

### Two comments about the same teardown line contradicted each other, and the one in the file that owns the behaviour was right

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** `TalariaApp.shutdown_sources` said cancelling the status task "is not enough on its own to satisfy R36 … a status command outliving Talaria depended entirely on the tick happening to be idle at exit". `StatusRunner.aclose`'s own docstring, forty lines away in another file, said the opposite: the tick's `finally` runs on cancellation, "so Talaria's own shutdown cannot leave a status child behind even if nothing calls `aclose()`". Measured by removing the `aclose()` call and re-running the pseudo-terminal teardown tests: no status child, no backgrounded grandchild, three times out of three. The runner's docstring was right; the app's comment overstated the line above it.

**Mechanism.** `task.cancel()` schedules a `CancelledError` into the coroutine, and the coroutine's `finally` blocks run as it unwinds. `_run_once`'s `finally` calls `_kill_process_group` *synchronously* before its first `await`, so the group is gone whether or not anything else asks. What `aclose()` actually adds is narrower and worth keeping: it sweeps before the loop reschedules anything, and it covers a tick driven by a task the app does not hold. That is now what the comment says, and `test_teardown_stops_a_status_child_this_app_does_not_own` is the case only `aclose()` can pass.

**Generalizable rule.** When two files comment on the same behaviour, believe the one that owns it — and when you cannot make a line's claim fail, either narrow the claim to what you *can* demonstrate or delete the line.

### A negative assertion with no positive in the same observation is one platform quirk away from vacuous

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** `test_talaria_adds_no_credential_of_its_own_to_its_environment` ended in `assert carrying <= launched_with`, where `carrying` is the set of environment variable names that hold the credential. An empty `carrying` satisfies it, so a platform whose environment read came back blind — a truncating `ps`, a hardened kernel, a container without `/proc` — would have passed the test while measuring nothing. Its only safety net was a *different* test in the same file proving the reader works at all. Changed to `assert carrying == launched_with`, which holds on this platform (measured: exactly `HERMES_DASHBOARD_SESSION_TOKEN` and `TALARIA_GATEWAY_URL`) and carries the positive half — the reader saw both names — in the same observation.

**Generalizable rule.** Write set assertions as equality, not containment, whenever the empty set would be a lie: `<=` is the shape an unmeasured measurement passes.

### A test that asserts against an environment block publishes that block to a public CI log the first time it fails

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** Two tests in `tests/transport/test_process_surface.py` wrote `assert CANARY_TOKEN in surface.environ` and `assert surface.environ.strip()`. pytest prints the operands of a failing assertion, truncating a long string to its leading characters — so the first red run on a shared machine would put an arbitrary slice of the developer's real environment into the output. This repository is public and its CI logs are public. Fixed by making the raw block private (`Surface._environ`) and exposing `carries()` (a bool), `names_carrying()` (variable *names*, never values), and `environ_is_readable` (a bool); a leaked name is a fact about Talaria, a leaked value is a fact about the machine.

**Generalizable rule.** Whatever a test puts inside an `assert` expression, assume it will one day be printed into a public log — reduce secrets to booleans and identifiers *before* the assertion, not inside its message.

### The verdict document understated its own evidence: two of the twelve "never called" methods had real Hermes answers on disk

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure), adversarial verification

**Evidence.** The daily-driver verdict said "Twelve of seventeen required methods have never been called against Hermes" and marked `session.create` and `prompt.submit` "not verified at runtime". Unit U2's live capture — taken by the TypeScript reference recorder against a real Hermes dashboard on loopback, 46 frames, sha256 `04c556ac…` — contains two JSON-RPC responses. Run through the repository's own `compare_shape` against U3's pins: the first (`session_id`, `stored_session_id`, `message_count`, `messages`, `info`) matches `session.create` with **no drift** and mismatches `session.resume` on seven keys; the second (`status`) matches `prompt.submit` with no drift. The document now says so, with the two qualifications that make it honest — the capture recorded server-to-client frames only, so the method names are read off the shapes and the sequence rather than off a recorded request, and the client that made those calls was not Talaria.

**Mechanism.** The sentence was true of *Talaria* and false as written, and the difference is one word. "Talaria has never connected to a Hermes gateway" survived scrutiny intact; "these methods have never been called against Hermes" did not, because a different client in an earlier unit had called two of them. An under-claim is safer than an over-claim and it is still an inaccuracy, and an inaccuracy in the direction of pessimism is the kind nobody checks.

**Generalizable rule.** Before writing "this has never been done", search the repository for the artefact that would prove otherwise — evidence collected by an earlier unit for a different purpose does not announce itself.


### The status runner leaked one process per tick, for exactly the shape its own comment claimed to have fixed

**Author.** v0.1 milestone-2, unit U10 (daily-driver closure)

**Evidence.** `StatusRunner._run_once`'s `finally` swept the status child's process group only `if process.returncode is None`, under a comment reading *"A command that backgrounds a worker with its pipes redirected (`worker & echo ok`) exits 0 immediately, so every non-timeout path used to return leaving that worker running — one leaked process per tick, forever"*. Measured against that exact shape with the pipes **not** redirected — `sh -c 'sleep 941 & echo marker'`, one `runner.tick()`, no teardown — the worker was still alive after the tick returned. The guard was skipping the sweep every time. Fixed by sweeping unconditionally in that `finally`; pinned by `tests/status/test_process_contract.py::test_a_backgrounded_worker_that_keeps_the_pipes_also_does_not_outlive_the_tick`, watched to fail with the `returncode is None` guard restored (1 failed, and 3 failed with the two pseudo-terminal teardown tests included).

**Mechanism.** Two facts had to be held at once and were not. `sh -c 'worker & echo ok'` exits its *leader* immediately, and asyncio's child watcher reaps that leader within milliseconds — so `returncode` is `0` long before the `finally` runs. Meanwhile the worker inherited the pipes, so `read_capped` never sees EOF and the tick blocks until its timeout. By the time the sweep was reached, its own guard was false. The one existing test that looked at this shape (`test_a_backgrounded_worker_does_not_outlive_the_tick`) wrote `sleep 937 >/dev/null 2>&1 &` — with the pipes redirected away, stdout reaches EOF at once, the tick ends normally, and the sweep that runs *before* the leader is reaped catches the worker. The redirection in the fixture was the difference between the covered case and the leaking one.

**Generalizable rule.** When a guard exists to make a fix safe, write the test for the case the guard *excludes*, not only the case the fix was written for — and if a fixture contains a detail that makes the scenario easier (a redirection, a short timeout, a flush), ask what the same scenario does without it.

### An interpretive comment is evidence about intent, never about behaviour

**Author.** v0.1 milestone-2, unit U10

**Evidence.** The leak above sat under nineteen lines of comment that described the leak accurately, named the command shape that causes it, and then guarded the fix in a way that disabled it for that shape. Nothing in the suite disagreed, because the only test aimed at the shape had redirected the pipes.

**Mechanism.** A comment is written when the author understands the problem, which is usually *before* the last edit. This one survived a later correctness edit — the pid-recycling guard — that silently negated it. A reader auditing this file for R36 would have read the comment, agreed with it, and moved on.

**Generalizable rule.** Treat a comment that claims a behaviour as a claim to be measured, not as a claim already measured. This repository has now had three of these; the rule is cheap and the alternative is auditing by reading.

### A frame source that raises left the interface running over a stream that had ended

**Author.** v0.1 milestone-2, unit U10

**Evidence.** `TalariaApp._pump` re-raised `CancelledError` and let every other exception escape into an `asyncio.create_task` nobody awaits. The task died, Python logged *Task exception was never retrieved*, and the app kept running: transcript frozen at the last frame, every control still live, nothing on screen saying the stream was gone. Reproduced on a real pseudo-terminal with a source that yields two frames and raises; before the fix the run hung until the harness's own 40-second timeout. Fixed by reporting the failure into the transcript and calling `App.exit(70)`; pinned by `tests/ui/test_teardown.py::test_a_failed_stream_is_named_and_closes_the_source` and `::test_an_induced_mid_stream_failure_still_restores_the_terminal`, both watched to fail with the clause reverted to a bare `pass`.

**Mechanism.** The `finally` closed the source and set `replay_complete`, so everything that *inspects* teardown state looked correct. What no observer had was the difference between "the corpus ended" and "the source broke" — one is the ordinary end of a replay and the other is a client that can no longer hear anything. R36 asks that teardown be reachable from an induced failure, and it was not reachable from this one at all.

**Generalizable rule.** A background task that owns the only path for data into the interface must not be allowed to die quietly; either its failure reaches the screen or the process ends. Silent is the one option that looks identical to working.

### The test suite could have attached to the operator's real Hermes gateway, and stopped only by luck

**Author.** v0.1 milestone-2, unit U10

**Evidence.** Wiring the live launcher made `tests/test_cli.py::test_main_exits_zero_on_a_well_formed_invocation` — a test written in U1 that simply asserted `main([]) == 0` — walk KTD11's credential chain and, had it found a credential, dial `DEFAULT_GATEWAY_URL`. On the machine running it, `hermes dashboard` was listening on `127.0.0.1:9119` at that moment (confirmed with `lsof -nP -iTCP:9119 -sTCP:LISTEN`). The run stopped at the interactive prompt because that shell had `HERMES_DASHBOARD_SESSION_TOKEN` unset and no `~/.talaria/credentials` file — verified after the fact, not before. Two fixes: the CLI test now replaces `run_live` with a double, and `tests/conftest.py`'s autouse fixture clears `HERMES_DASHBOARD_SESSION_TOKEN` for every test in the suite.

**Mechanism.** The repository-wide isolation fixture cleared every `TALARIA_*` variable, because it was written to isolate *configuration*. The credential variable is not a `TALARIA_*` variable and is not configuration, so it was never in scope — and it did not matter until a unit turned a previously inert code path into one that dials. The dangerous property of this class of near-miss is that nothing failed: a green suite that attached to a live gateway and created a session would look exactly like a green suite that did not.

**Generalizable rule.** When a unit makes a previously inert path live, re-ask what the *existing* tests now do — the new tests were written with the new behaviour in mind and the old ones were not. And isolate credentials by name, not by the namespace the configuration happens to use.

### R1's environment clause cannot be met by any change to Talaria, and the honest scope is narrower than the requirement

**Author.** v0.1 milestone-2, unit U10

**Evidence.** Measured on a running process built by the real launcher and holding a live credential: argv carries no token, no `?token=` URL and no endpoint (`ps -ww` on macOS, `/proc/<pid>/cmdline` on Linux), and every environment entry carrying the credential is one the process was launched with. The inherited `HERMES_DASHBOARD_SESSION_TOKEN` is visible for the process's whole life. Both halves are pinned in `tests/transport/test_process_surface.py`, including a test that asserts the *failure* so it cannot quietly become true.

**Mechanism.** The kernel snapshots the environment block at `exec`; `/proc/<pid>/environ` serves that snapshot regardless of what the process later does to `os.environ`, and macOS exposes the same through `ps -E` to the owning user. KTD13's rule — credential in the query string, never argv — is about the half a client controls, and R1's wording extended it to a half no client controls.

**Generalizable rule.** When a requirement cannot be met in full, split it at the boundary of what the code controls, prove that half, and file the other half against the operator's procedure — never widen the passing half's wording until it covers both.

### A mutant that survives because a second code path did the work is a redundancy report, not a coverage report

**Author.** v0.1 milestone-2, unit U10

**Evidence.** Reverting the status runner's per-tick group sweep left both pseudo-terminal teardown tests green, because `StatusRunner.aclose` had been widened in the same change and was doing the same job at teardown. Splitting the mutation — tick-only, teardown-only, both — showed the teardown half was reachable from no test the suite could construct: cancelling the status task runs the tick's `finally` before `aclose`'s first `await` returns, so the group is already gone by the time control arrives. The widened branch was removed rather than kept, and the per-tick sweep was pinned by a new unit test that kills its own mutant.

**Mechanism.** Two paths to one effect make each other's tests pass. The mutation table read as "well covered" until the paths were separated, at which point one of them turned out to be code nothing could exercise — this repository's own standing rule against exactly that.

**Generalizable rule.** When a fix touches more than one path to the same effect, mutate each path alone before mutating them together; a mutant that survives alone is either an untested path or an unreachable one, and those need opposite responses.

### A working call is not a working feature: `command.dispatch` serves about a seventh of the catalogue

**Author.** v0.1 milestone-2, unit U9 (slash commands and paste collapse), adversarial closing round

**Evidence.** U9 shipped with `TalariaApp.dispatch_command_live` sending every gateway-owned command through `command.dispatch`, and every test passed, because the loopback stub answered every name the test asked about. Reading the handler at the pin settles it: its last line is `_err(rid, 4018, f"not a quick/plugin/bundle/skill command: {name}")` (`tui_gateway/methods_tools.py:1070`). Parsing the registry at the same pin gives 90 `CommandDef` rows — 34 `Session`, 19 `Configuration`, 19 `Tools & Skills`, 17 `Info`, 1 `Exit` — of which 8 are `gateway_only`. The catalogue builder drops a row when `cmd.name in _TUI_HIDDEN or cmd.gateway_only` (`methods_tools.py:272`) and the four hidden registry names are all inside the `gateway_only` eight (`tui_gateway/server.py:11504`), so a real catalogue carries **82** — and only about 11 of those names are among the twelve `command.dispatch` hardcodes. Hermes's own client calls `slash.exec` first and falls back to `command.dispatch` in the `.catch()` (`ui-tui/src/app/createSlashHandler.ts:147-166`). Fixed by re-encoding that ordering; pinned by `tests/transport/test_commands.py::test_an_ordinary_registry_command_runs_over_slash_exec`, watched to fail with `slash.exec` removed from the call path (12 failures).

**Mechanism.** The stub was built from the *shapes* `command.dispatch` returns, which is the right source for decoding and the wrong source for routing. Nothing in the six result shapes says which commands reach them, so a suite that transcribes reply bodies faithfully can be complete about decoding and silent about reachability. The failure would have been invisible in use, too, until an operator typed `/model`: the catalogue's blank availability marker means "this dispatches", so the listing asserted that most of those 82 rows worked.

**Generalizable rule.** When a client re-encodes a protocol, read the handler's **refusal** paths, not only its success paths — the last line of a dispatcher tells you what it is *not* for, and that is the half a fixture built from success bodies can never contradict.

### An alias the gateway resolves can land on a name the client owns

**Author.** v0.1 milestone-2, unit U9, adversarial closing round

**Evidence.** `resolve_command` consulted the Talaria-local four using the typed name, then resolved the gateway's `canon` map, then dispatched. The registry defines `CommandDef("quit", …, "Exit", cli_only=True, aliases=("exit",))` (`hermes_cli/commands.py:330-331` at `7f4d15515`), so a real catalogue carries `canon["/exit"] = "/quit"`. Measured against the shipped code with a catalogue built as the gateway builds it: `resolve_command("/exit", catalog)` returned `GatewayInvocation(name='/quit', …)`. The operator types the exit command, `quit` goes over the socket, the gateway does not implement it, and nothing exits. Fixed by re-checking the local set against the *canonical* name; pinned by `tests/domain/test_commands.py::test_an_alias_the_gateway_resolves_onto_a_local_name_stays_local` and `tests/transport/test_commands.py::test_exit_leaves_talaria_instead_of_going_to_the_gateway`, both watched to fail with the second check removed.

**Mechanism.** The listing-level protection was real but pointed the wrong way: `decode_catalog` shadows a gateway *row* whose name collides with a local one, so `/quit` never appears twice. An alias is not a row. It lives only in `canon`, so nothing in the listing could shadow it, and the ordering guarantee ("local before catalogue") was stated over the typed name while the dangerous name was the one the catalogue produced.

**Generalizable rule.** A precedence rule has to be applied at every point where the name can change. Resolving an alias *is* such a point, so every check that ran before resolution runs again after it.

### Parametrizing over the constant under test writes a test that deletes its own case

**Author.** v0.1 milestone-2, unit U9, adversarial closing round

**Evidence.** A verifier reported that dropping `/mouse` from `CLIENT_LOCAL_NAMES` left the whole suite green. The fix was a test asserting each of the four names is refused, written as `@pytest.mark.parametrize("name", sorted(CLIENT_LOCAL_NAMES))`. Re-running the same mutation: **still green** — removing `/mouse` from the constant removed the `/mouse` case from the parametrization, so the test that existed to catch the deletion silently shrank by one. Fixed by writing the four names out literally in the test; the mutation then fails.

**Mechanism.** This is the "assertion that cannot fail" that U8's five rounds kept producing, in its parametrized form. It is harder to see than the blank-screen version because the test body contains a real, sharp assertion — the vacuity is in where the cases come from, not in what each case claims.

**Generalizable rule.** A test's *inputs* must not be derived from the thing it is testing. If deleting a value from the code under test also deletes the case that would have caught the deletion, the test is decorative.

### Overriding a Textual handler does not replace the one it overrides

**Author.** v0.1 milestone-2, unit U9 (slash commands and paste collapse)

**Evidence.** `ChatTextArea._on_paste` was added to intercept a large paste. Every paste was then inserted **twice**: `tests/ui/test_composer.py::test_a_several_hundred_line_paste_inserts_without_submitting` measured **798 newlines from a 400-line paste**, and `::test_wide_and_combining_characters_survive_the_round_trip` measured `'端末エミュレータ端末エミュレータ' != '端末エミュレータ'`. The two tests already existed and both caught it on the first run after the override landed.

**Mechanism.** Textual does not resolve a handler through the MRO the way a normal method call does. `MessagePump._get_dispatch_methods` (`textual/message_pump.py:758-798` in Textual 8.2.8) loops `for cls in self.__class__.__mro__` and yields `cls.__dict__.get(f"_{method_name}")` from **each** class, so both `ChatTextArea._on_paste` and `TextArea._on_paste` were invoked for one event. The override called `super()._on_paste(event)` to do the literal insert, and then the framework called the base handler again. The loop's one exit is `if message._no_default_action: break`, which `Message.prevent_default()` sets — so `prevent_default()` is what makes an override *be* the handler rather than an addition to it.

The same class's existing `_on_key` override never showed this, and the reason is worth recording because it is why the hazard stayed invisible: `TextArea._on_key` calls `prevent_default()` itself for an ordinary printable key, so the MRO loop broke before reaching the base handler a second time. `TextArea._on_paste` does not. An override is safe or unsafe depending on what the *base* handler happens to do, which is not a property you can read off your own code.

**Generalizable rule.** In Textual, an `_on_*` / `on_*` override runs *in addition to* every same-named handler in its base classes. Call `event.prevent_default()` when the override is meant to replace one, and never infer from a working override in the same class that the pattern is safe.

### A background call added at mount changed three shared surfaces at once

**Author.** v0.1 milestone-2, unit U9

**Evidence.** U9 made `TalariaApp` read `commands.catalog` once when it mounts in live mode. Nothing about the catalogue was wrong; the *unprompted call* broke 29 existing tests and one production behaviour, in three distinct ways:

1. **Exact-call assertions.** Twenty-five tests in `tests/ui/test_prompts.py` and `tests/ui/test_live_wiring.py` assert `dispatcher.calls == [(method, params)]`. Every one now had `('commands.catalog', {})` at index 0.
2. **A one-shot gate in a test double.** `HoldingDispatcher` parks its *first* call so a test can observe the window while an answer is in flight. The catalogue fetch became the first call and consumed the gate, so four in-flight tests ran with the window already closed — they failed loudly here, but the failure mode of a test that keeps passing over a consumed gate is silent.
3. **A stolen notice bar.** `tests/transport/test_reconnect.py::test_a_local_credential_problem_is_not_reported_as_a_gateway_rejection` went red because the composer showed `commands.catalog was not sent — not connected to a gateway` where it had shown `set HERMES_DASHBOARD_SESSION_TOKEN`. The background read overwrote the one line that told the operator what to do, with a line naming a *symptom* of that same problem.

**Mechanism.** All three follow from the same thing: a call nobody asked for shares every surface with calls somebody did — the call log, the double's ordering assumptions, and the single-line notice bar. The first two are test-side and the third is real: precedence on a one-line surface is decided by arrival order unless someone decides it deliberately, and background work always arrives last.

A fourth, separate defect came from the same change and is worth its own note: issuing the fetch from `on_mount` is too early against a real socket. `LiveSource` dials asynchronously, so the call resolved `not connected` before the handshake completed and the listing stayed unavailable for the whole session. The fix makes the fetch idempotent and re-runs it whenever the transport reports `connected` — one path covering the mount case (a dispatcher double is usable immediately) and the socket case (the connect callback retries).

**Generalizable rule.** Adding an unprompted call to a shared component is a change to every surface that call touches, not just to the feature that wanted it. Before adding one, ask what already reads the call log, what already assumes the first call is the operator's, and what one-line surface it will now write to last.

### The inert-control rule had only ever been checked in one direction

**Author.** v0.1 milestone-2, unit U9

**Evidence.** AE11's rule is that a control which cannot act must say so rather than quietly do nothing, and the suite checks it thoroughly — for *replay*. Adding U9's `/pause`, `/resume` and `/speed` surfaced the mirror case, which nothing covered: in a **live** session, F8, F9 and F10 flipped `ReplayControls` and reported `paused · 1x`. `ReplaySource` is the only consumer of that object (`talaria/replay/source.py:132,136`), and a live session is fed by `LiveSource`, which never reads it. So three bound keys reported success and changed nothing observable.

Fixed by routing all six entry points — the three keys and the three commands — through one `_pacing_refused_live` helper, and pinned by `tests/transport/test_commands.py::test_the_pacing_function_keys_refuse_a_live_session_too` and `::test_a_pacing_control_in_a_live_session_refuses_out_loud`. Removing the mode check fails six tests; verified in a disposable clone.

**Mechanism.** The refusal was implemented as "replay refuses the controls that need a gateway", which is a statement about one mode. The constraint underneath is symmetric — *a control that cannot act in the current mode says so* — and the other half of it had no owner because replay-only controls were never thought of as controls that could be wrong.

**Generalizable rule.** A rule stated for one mode is half-tested by construction. When a rule mentions a mode, write the sentence without the mode and check the other side of it.

### The four commands the gateway advertises and does not implement need two facts to identify

**Author.** v0.1 milestone-2, unit U9

**Evidence.** `commands.catalog` lists `/density`, `/logs`, `/mouse` and `/sessions` from `_TUI_EXTRA` (`tui_gateway/server.py:11514` at `7f4d15515`). No gateway handler implements them; they are handled inside Hermes's own React terminal UI, so Talaria must list them as unsupported rather than dispatch them. Matching on the four names alone is wrong, and the gateway's own code says why: the catalogue builder skips a `_TUI_EXTRA` row whose name collides with a real registry command, with the comment "The registry entry is canonical" and `/sessions` as its worked example (`tui_gateway/methods_tools.py:290-297`). A name-only rule would mark a genuinely dispatchable `/sessions` unsupported the day the registry adds one.

The second fact is the category. The four extras are filed under `TUI`, and **no** `CommandDef` in `hermes_cli/commands.py` uses that category — verified at the pin by counting every three-positional-argument `CommandDef` call: 33 `Session`, 17 `Info`, 12 `Configuration`, 1 `Exit`, and zero `TUI`. Requiring name **and** category `TUI` is therefore precise where either half alone is not. Pinned by `tests/domain/test_commands.py::test_a_registry_command_reusing_a_tui_name_is_not_marked_unsupported`, which was watched to fail with the category clause removed.

**Mechanism.** The catalogue is a merge of three sources — a registry, a config file, and a filesystem scan — and the merge has a dedup rule. Any classifier that reads one field is reading the merge's output while ignoring the rule that produced it.

**Generalizable rule.** When a remote list is built by merging sources with a precedence rule, classify entries on enough fields to reconstruct which source won; a single field describes the entry, not its provenance.

### Four fixes that worked for the first case, and the shape they share

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth and final adversarial round

**Evidence.** Round 4 shipped eight fixes. Two adversarial reviews re-broke them and found that four were complete only for the case they were written against:

- `PromptRegion.reveal_actions` looped over the cards and `return`ed inside the loop body, so it inspected the first card and stopped. With a clarify parked above an approval, the clarify's one-row input was already visible, the scroll was a no-op, and the approval below kept its `waiting for you` title while its four buttons sat at `y=16` against a region ending at row 14. Reproduced: `"once"` **absent** from `export_screenshot()` with the command body, the card border and the title all **present** in the same screenshot, `scroll_offset == (0, 0)`, `max_scroll_y == 3`, and `pilot.click("#choice-0")` yielding `dispatcher.calls == []`.
- The guard that keeps a bridge from writing into the buffer it serves keyed off `verdict.restore`, which is `disposition == "not_sent"` and nothing else. Refused, expired and delivery-unconfirmed `terminal.read.respond` outcomes each still wrote one line into the transcript the read serves.
- `defang`'s table said it was "the Unicode bidirectional formatting set plus the invisible-but-not-formatting characters that share its effect" and held eighteen codepoints. Verified by direct call, `U+E0001` and `U+E0020`–`U+E007F` — the Unicode Tag block, category `Cf`, no ink, and the current standard carrier for text hidden inside a string aimed at a language model — passed straight through, as did `U+2061`–`U+2064`, `U+FFF9`–`U+FFFB`, `U+180E`, the variation selectors and the Hangul fillers.
- `age_out_approvals` removed the prompt from `state.prompts`, and `turn_status` reports `waiting` only while `state.prompts` is non-empty — so the withdrawal sent the turn back to `streaming` and the screen said `working…` about a session Talaria had just stopped offering any way to unblock.

**Mechanism.** All four are the same move: the fix was written against the reproduction rather than against the rule the reproduction violated. "Bring the control back" became "look at the first card"; "a bridge must not write into the buffer it serves" became "the restore branch must not write"; "replace what a terminal would obey or hide" became "replace the characters in the Trojan Source paper"; "a waiting session must not look like a working one" became "a *registered* prompt makes the turn `waiting`". Each is a correct statement about the instance and a strictly narrower statement than the constraint, and the gap is invisible from the reproduction because the reproduction is inside it.

**Generalizable rule.** After a fix passes its reproduction, restate the constraint in one sentence with no reference to the case, then ask which inputs satisfy the sentence and not the code. A fix aimed at a reproduction converges on the reproduction; only a fix aimed at the constraint converges on the constraint.

### Two of eight round-4 fixes were unpinned, and the suite could not tell

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round

**Evidence.** Two round-4 behaviours survived deliberate removal with all 634 tests green. Moving `_age_out_approvals()` from above `_render_tick`'s `if not self._dirty: return` to below it changed nothing the suite could see. Deleting the whole `CommandPanel.Rewrapped` channel — the `post_message` and the handler together — changed nothing either; both reviews found this independently.

The causes are different and both are worth naming. The age-out's ordering was untested because **every stale approval in the suite was stale on arrival**: ingest marks the app dirty, so the first tick after ingest passes the dirty check and withdraws it either way. No test had an approval that went stale while the session sat quiet, which is the only way it ever happens in a real session — and the only arrangement in which the ordering matters. The `Rewrapped` channel was untested because it and `PromptRegion.on_resize` are two triggers for one action, and every test exercised an arrangement where both fired, so the suite proved only that at least one did.

Instrumenting both triggers over a run answered the second question rather than arguing it. Feeding approvals into a 120x40 screen: the first three mounts each produce a region `Resize` *and* a `Rewrapped`; from the fourth on the region has reached its `max-height: 70%` and stops resizing, so `Rewrapped` fires **alone**. That is the third-or-later approval at an ordinary terminal size. Deleting only the `post_message` now fails exactly one test and leaves the resize tests green.

**Mechanism.** A test suite measures the behaviours it has arrangements for. Both gaps are arrangement gaps rather than assertion gaps: no assertion could have caught the age-out ordering without a quiet session, and no assertion could have separated the two reveal triggers without a mount that fires only one of them. Redundant triggers are the more dangerous of the two, because the redundancy makes the suite pass *while the design intent is unrecorded* — nobody can tell whether the second trigger is a considered belt-and-braces or a leftover.

**Generalizable rule.** When two mechanisms can satisfy one requirement, the suite must contain an arrangement in which only one of them can fire — otherwise delete one, because a guard nothing can exercise is a guard nobody can trust. And when a behaviour is driven by the passage of time rather than by an event, the test has to let time pass with nothing else happening; a fixture that supplies an event supplies the wrong clock.

### A withdrawal removes the evidence that the session was blocked

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round

**Evidence.** Measured on the real app with a turn streaming and an approval arriving mid-turn: once `age_out_approvals` fires, `turn` is `streaming`, `pending_prompts` is `0`, the activity line is `working…`, and `working…` is present in `export_screenshot()`. `turn_status`'s own docstring forbids exactly that claim, and KTD5's status contract carries it too — so an external consumer reads `turn='streaming', pending_prompts=0` for a session that may be blocked.

**Getting the severity right mattered more than the finding.** The gateway fails **closed and returns**: `tools/approval.py:4050` yields `"approved": False, "outcome": "timeout"`. So under the default 300-second configuration the agent genuinely resumes and `streaming` is not a lie. The lie is the other case — a deployment that raised its approval timeout above Talaria's hardcoded `APPROVAL_STALE_AFTER`, where Talaria withdraws early, the gateway is still waiting, and `working…` describes a session that will never move. Talaria cannot tell the two apart.

**Mechanism.** The status was derived from the *registry* rather than from the *history*: `waiting` meant "a prompt is registered", so unregistering one asserted "not waiting" as a side effect of forgetting. A derived state that reads only the current collection cannot express "this used to be true and I no longer know", which is the honest answer after any local withdrawal. `SessionState.withdrawn_approvals` carries that third state, and it is spent on the screen rather than on the status document because KTD5 freezes the turn field at four values.

**Generalizable rule.** When a status is derived from a collection, removing an entry silently asserts the negative. If the removal was the *client's own decision* rather than an observation, the negative is unproven — carry the withdrawal explicitly and say "unknown", because "unknown" and "no" are different claims and only one of them is defensible.

### A raw Cf ban is one lookup table; a bidi ban is a reading list

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fifth adversarial round

**Evidence.** `defang`'s table was assembled from the Trojan Source enumeration — bidi overrides, isolates, implicit marks and the common zero-widths — and its docstring claimed the general property. Unicode 15.0 has **170** characters in general category `Cf`; the table covered 18 of them. The gap that matters is the Tag block, `U+E0020`–`U+E007F`: a complete invisible copy of ASCII, which is how hidden instructions are carried into text destined for a language model. On an approval card that means the rendered command and the executed command can differ with nothing on screen to see, which is the exact defect the bidi work was done to close.

The table is now 26 ranges — every `Cf` character plus the variation selectors and the Hangul fillers, which are not `Cf` and draw nothing anyway — expanding to ~430 entries once at import. Round 4's reason for enumerating rather than deriving still holds and is kept: no per-character Python loop on the hot path, no 1.1M-codepoint scan at import. What changed is that the enumeration is now **pinned against `unicodedata` by a test** that walks the code space and asserts the table covers every `Cf` character, so a Unicode release that adds one fails the suite instead of passing silently.

**Mechanism.** The table was built from a threat write-up, and a threat write-up is a list of *examples of a property*, not the property. Copying the examples produces a control that stops the attack in the paper and the next variation of it, and nothing else. The property here — "this codepoint changes the drawing without occupying a cell" — is already computable, which is what makes the derivation-as-test possible.

**Generalizable rule.** When a security control is a list, find the machine-checkable property the list is a sample of and assert the list against it in a test. Enumerate for speed if you must, but never let the enumeration be the only statement of the rule — and never let a comment claim the property while the code holds the sample, because the next reader will trust the comment.

### A retry loop that writes into the buffer it reads, and the render tick that fed it

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Evidence.** `terminal.read` is the one bridge Talaria answers with no human: `_answer_unattended_prompts` runs at the end of every render pass, dispatches an answer for any terminal-read row it sees, and `_answering` — the set that stops a second dispatch — is discarded in a `finally`, so it re-arms the instant the call ends. When that call ended in `not_sent`, `_record_prompt_outcome` took the generic `restore` branch: it put the prompt **back** into the registry and wrote `terminal read not answered — …` into the transcript.

Both halves are the loop. The restored row is dispatched again on the next tick; the transcript line goes into the very buffer the read serves, so each answer is larger than the one before it. Measured with the render loop actually turning: three cycles produced **6** `terminal.read.respond` calls with the answer body growing from **159 to 884 characters**, and at a 10ms coalesce interval **136 respond calls and 137 transcript lines in 400 ms**. Production's interval is 50ms, so about twenty calls a second, unbounded, for as long as the socket is down.

The same function states the rule this branch broke, two branches later: a *clean* terminal-read writes nothing, because "the line would go into the very buffer this bridge serves, which makes the next read differ from this one because of this one". The failure path did not inherit the rule the success path was written around.

**Why three rounds of tests could not see it.** `live_app` sets `coalesce_interval=3600.0` and every test calls `render_snapshot()` explicitly. That is a good decision for assertions about what is on screen after a specific change — it is documented, and it removed three real flakes — and it makes every self-re-arming defect invisible, because the loop needs a second tick nobody fires. The fix's own test takes a 10ms interval and lets forty ticks run.

**Mechanism.** An error path was written by pattern-matching the four bridges that have an operator, and "restore" means "re-offer the control to the human" — which is meaningless when there is no human. Underneath that, the dispatcher was a *level-triggered* loop: it acts on the presence of a row rather than on the event of a row arriving, so any path that leaves the row in place is a retry at the tick rate, whether or not anyone designed a retry.

**Generalizable rule.** A component that both reads a buffer and can write to it must never write to it on its own failure path — the write changes the next read's answer, so the failure is not idempotent and cannot converge. And when a dispatcher fires on *state* rather than on *events*, every outcome of the thing it dispatches has to remove that state; a bound placed on the dispatcher instead treats the symptom and leaves a row on screen that nothing will ever answer.

### The buttons left the screen when the terminal narrowed, and the card went on looking live

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Evidence.** `CommandPanel` recomputes its wrap in `on_resize` and calls `update()`, which grows the widget *after* layout has already placed the card's height. Reproduced by mounting an approval with a 346-character single-line command at 120x40 and calling `pilot.resize_terminal(60, 20)`: the panel went from four rows to seven, the three buttons landed at `y=17` while the prompt region ended at row 14, `"once"`, `"session"` and `"deny"` were each **absent** from `export_screenshot()` while six rows of command body were present, the card's bottom border was gone, and `await pilot.click("#choice-0")` produced `dispatcher.calls == []`.

Stable, not transient — six further renders did not correct it. The recovery existed and was never offered: three `Tab` presses reach the buttons, and `app.prompts.scroll_end()` makes the same click work.

**Mounting fresh at 60x20 is fine.** The buttons land at `y=14`, inside the region, and the click works. The defect is the resize path alone, which is precisely the path `tests/ui/test_prompts.py` had zero occurrences of the word `resize` in: every screenshot in the file was taken at a size the card was *mounted* at.

**Mechanism.** Two correct decisions compose into a failure. The panel must wrap to its rendered width, so it can only know its height after layout; the region must be bounded (`max-height: 70%`) so a queue of approvals cannot eat the transcript. Nothing owned the interval between "the content grew" and "the viewport is unchanged", so the growth went below the fold. `PromptCard` now names its answering control (`action_widget`) and `PromptRegion` scrolls it back into view on both triggers — the terminal resize and the panel's own `Rewrapped` message. It scrolls to the **first** card rather than the last, because `deny all` applies to the whole queue from whichever card carries it, and reaching for the first keeps the oldest command — the one the gateway resolves first — on screen.

**Generalizable rule.** A widget whose height depends on its rendered width has not finished laying out when its parent has, so a bounded scrolling parent needs an explicit "keep the control visible" step. Test it by *changing* the terminal size rather than by choosing one: a card that composes correctly at every size you mount it at can still be broken by every size you resize it to, and the second set is the one an operator produces.

### Bidi overrides and zero-width characters became an attack surface the moment the command was rendered

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Evidence.** `defang`'s translation table covered `range(0x00, 0x20)` plus `0x7F` and nothing else. A command containing U+202E RIGHT-TO-LEFT OVERRIDE survived unmodified into `CommandPanel.rows`, into `export_screenshot()`, and into the transcript's arrival entry; a U+200B ZERO WIDTH SPACE inside `rm -rf <path>` was invisible on screen and counted as zero cells by `chop_cells`, so the wrap's column arithmetic disagreed with what the terminal draws.

**State precisely what is reproduced and what is not.** That the characters survive unmodified is reproducible and is now pinned. That a real terminal *reorders* the glyphs is not demonstrable through `export_screenshot()`, because an SVG screenshot performs no bidi reordering — the assertion is about the bytes reaching the renderer, not about the picture a terminal would draw from them.

**Mechanism.** The module's docstring enumerated three interpreters between a string and a terminal cell — Rich markup, ANSI escapes, other C0 controls — and all three are found by looking for a *marker byte*. The fourth interpreter is the terminal's own Unicode bidirectional algorithm, which has no marker to look for and is not opt-in. This was harmless while the command was never rendered; the third round's fix, which put the command on the card because the operator could not otherwise see what they were granting, is what turned it into a surface. **A fix that increases what is shown increases what can be shown dishonestly**, and the review of that fix has to include the new surface, not only the defect it closed.

One cost is taken deliberately: U+200D ZERO WIDTH JOINER builds emoji sequences, so agent prose containing one now renders as its component emoji with a marker between them. `defang` is deliberately one function rather than a strict version for commands and a lenient one for prose — two rules means one of them is eventually applied to the wrong string.

**Generalizable rule.** When you start rendering attacker-influenced text that you previously only stored, re-enumerate the interpreters between the string and the screen — including the ones with no escape character, which are the ones a sanitizer written by pattern-matching on control bytes will always miss.

### A count that summed two groups asserted a fate the client could not know, and over-counted when the button was pressed twice

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Evidence.** The third round taught deny-all to report `DenyAllScope.total = len(taken) + len(already_in_flight)`, because reporting only the cards this call cleared said "2 denied" while the gateway's `all: true` swept three. The docstring called `total` "the honest count for the operator: how many approvals the gateway just denied". It is false in exactly the case `already_in_flight` exists to cover: such an approval has its **own** `approval.respond` on the wire, and that respond may carry an affirmative. Reproduced with two calls outstanding simultaneously — `{'choice': 'once'}` and `{'choice': 'deny', 'all': True}` — and a transcript holding two contradictory claims about one command:

```
denied every waiting approval: 2 waiting, the gateway did not say how many it resolved
approval answered: once · command: rm -rf /
```

The same sum over-counted under repetition, because any approval arriving inside a deny-all round trip mounts a card whose only action is "deny all". Reproduced: three approvals, two presses, transcript reading `… 3 waiting` then `… 2 waiting` — **five denials reported for three approvals**.

**Mechanism.** One number was asked to answer two questions — "what did this call decide" and "what will the gateway's flag reach" — and the second question has no answer available to the client at all, because the ordering is resolved at the gateway. Summing them produced a number that was wrong for both. The fix reports them as two clauses and labels the second as undecided; the *first* clause counts only prompts this call removed from the registry, which is also what bounds repeated presses, since a press that removes none is refused.

**Generalizable rule.** A count is a claim. Before summing two groups into one number, check that the same verb is true of both — here "denied" was true of one group and unknowable for the other, and the sum asserted it of both. When a client cannot know an outcome, the honest report is a separate clause that says so, not a larger number.

### The approval card had no timeout, because the gateway announces one for every bridge except that one

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), fourth adversarial round

**Evidence.** Read at the pin (`git -C ~/.hermes/hermes-agent show 7f4d15515:tui_gateway/server.py`, lines 2981-2998): the gateway emits `<bridge>.expire` for exactly four bridges — `secret`, `sudo`, `clarify`, `terminal.read` — and not for approval, which does not use that bridge at all. `tools/approval.py` drops its own entry on timeout and on interrupt through `_drop_entry()` with no emit. Talaria's `_PROMPT_EVENTS` correctly has no `approval.expire`; nothing else aged an approval out either, and `PendingPrompt.opened_at` was recorded and never read.

The harm is not clutter. Reproduced: a stale approval plus a genuine later one both project as `answerable=False` with "more than one approval is waiting…", and `turn` pins at `waiting` — so the operator cannot allow the command they actually want to allow, and the only offered action denies it. **A phantom does not merely persist; it disables the rule that protects the real one.**

**Mechanism.** The registry was built to be event-driven, which is right, and four of five bridges supply the closing event. The fifth was covered by the same code with no closing event in existence, and nothing in the shape of the code says so — the absence of a key in `_EXPIRE_EVENTS` reads as "nothing to do" rather than "nobody will ever tell us".

**Generalizable rule.** When a lifecycle is closed by peer events, enumerate the states the peer never announces and give each one a local rule. And check what a stale entry does to the *rules that read it*, not only to the screen: a phantom in a safety predicate's input is a disabled safety predicate.

### The approval card showed the warning and never showed the command, because the gateway sends both and one of them is always populated

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), third adversarial round

**Evidence.** `approval.request` carries a `command` field and a `description` field, and at Hermes `7f4d15515` both are populated on every gateway approval: `tools/approval.py:3651-3660` builds `{"command": redact_sensitive_text(command), "description": redact_sensitive_text(combined_desc), …}` where `combined_desc` is `"; ".join(desc for _, desc, _ in warnings)` (`:3616`) — the *pattern warnings that triggered the prompt*, not the command. `tui_gateway/server.py:1655-1674` forwards both untouched apart from redaction.

Talaria's registry reduced the pair to one string, `description or command or "approval requested"`, and the card rendered that single string as the whole question line. Reproduced at 80x24 with a payload shaped as the pin builds it (`command: "rm -rf / --no-preserve-root"`, `description: "recursive delete outside the workspace"`): the card read `approval: recursive delete outside the workspace` above four buttons, `"rm -rf"` was **absent from `export_screenshot()`**, clicking `#choice-0` granted it, and the transcript recorded only the description — so the command was not in the audit trail either.

The shipping terminal UI does the opposite deliberately, with the reason in a source comment: `ui-tui/src/components/prompts.tsx:97-99` puts `description` in a one-line header and wraps `command` into the panel body, "the full command must be reviewable before approving", with a `… +N more lines` marker at ten rows (`CMD_PREVIEW_LINES`, `:16`).

**Mechanism.** The fallback chain reads as defensive — prefer the human-readable field, fall back to the raw one — and it is exactly wrong here, because the field it prefers is the one that is always present and never contains the thing being decided. A fallback only degrades safely when the preferred value is a *better* answer to the same question; these two fields answer different questions, so `or` silently picked the wrong one every single time rather than occasionally. The failure is invisible in review because the line it produces is fluent English about the right subject.

Two layout facts came out of the fix and both are the same shape as the earlier zero-height defect. Wrapping to `event.size.width` inside a `Resize` handler wraps to the widget's *outer* width, so Rich soft-wraps every row a second time a few cells from its end: a six-row cap rendered as fourteen shredded rows and pushed the truncation marker off the card. `content_size.width` is the renderable width. And once the card carries a wrapped body, two queued approvals can want more rows than the prompt region may take from the transcript — so the region is a `VerticalScroll`, because a plain container clips against its own edge with nothing on screen to say so, which is the same silent truncation the overflow marker exists to prevent, one level up.

**Generalizable rule.** When a protocol sends two fields and a client renders one, check what the *sender* puts in each at the revision you are reading — not what the names suggest. And never let `a or b` choose between two fields that answer different questions: if both are worth sending, both are worth rendering, and the one carrying the irreversible decision is the one that must not be the fallback.

### An answer in flight is still the gateway's, and the rule that counted approvals was counting the screen

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), third adversarial round

**Evidence.** `approval.respond` takes no discriminator: it pops the oldest entry in the session's queue (`tools/approval.py:2214-2222`). Talaria's safety rule is therefore "refuse to answer while more than one approval is outstanding, and offer deny-all instead", and both consumers — the refusal in `respond_to_prompt` and the unanswerable marking in `prompt_view` — read `SessionState.outstanding_approvals`, which iterated `self.prompts` alone.

`respond_to_prompt` moves a prompt out of `prompts` into `answering` **before** the call goes out, so for the length of one round trip the approval just answered was invisible to the rule that exists to stop a second one being answered. Reproduced end to end with a dispatcher that parks its first call: approval `rm -rf /data` answered; a second `approval.request` (`ls`) arrives inside the round trip and is marked `answerable=True` with full affirmative buttons; the operator answers it; **two `approval.respond` calls are in flight** against a FIFO resolver. When the first returns `not_sent`, `restore_prompt` puts `rm -rf /data` back and the operator's next press lands on the `ls` entry — or, mirrored, a command they denied has already been approved.

This is not a race that needs adverse scheduling. `_spawn_live` runs each respond as its own task precisely so the pump keeps rendering, so the window is one the operator is looking at a live interface in, and the interface invites the second press the moment the first is sent.

The same root cause under-counted deny-all: the gateway's `all: true` resolves **every** entry (`resolve_gateway_approval(..., resolve_all=True)` over `list(queue)`), so one in flight plus two on screen produced `denied every waiting approval: 2 on screen, None resolved` while the gateway denied three — one of which Talaria had separately recorded as `approval answered: once`.

**Mechanism.** "Outstanding" was quietly redefined by the data structure it was read from. The registry has two containers because the *client* needs to know which prompts have a control on screen; the safety rule is about the *gateway's* queue, and those two sets differ for exactly as long as a call takes. Merging them also has to sort — by frame `seq`, not by concatenation — because `answering` holds what was answered most recently, which is routinely older than what is still on screen, and the order is a claim about which command an answer would reach.

Deny-all needed the two questions separated rather than merged: the set it may restore or settle is what *this* call took out of the registry, and the number it reports is every approval the gateway will resolve. A single return value served both and was necessarily wrong for one of them.

**Generalizable rule.** When a safety predicate is named after a state ("outstanding", "pending", "active"), write down whose state it means — yours or the peer's — before choosing which collection to read. A client-side container that empties on send describes the client, and any rule about what the peer still holds must survive the round trip that empties it.

### The one action offered in the dangerous case was the one path that had never been hardened

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), third adversarial round

**Evidence.** The single-answer path had been taught, over two earlier rounds, to read three independent signals before writing a transcript line: the JSON-RPC envelope, U7's delivery table, and the reply *body* (a bridge that already expired answers `{"status": "expired"}`; an approval resolving nothing answers `{"resolved": 0}` — both JSON-RPC successes). Deny-all read none of them. Reproduced by clicking `#deny-all` with two queued approvals: a confirmed `{"status": "expired"}` produced "denied every waiting approval: 2 on screen, None resolved" — the gateway threw the denial away and the interface said it was applied; `NO_REPLY_IN_TIME` and `LOST_WITH_TRANSPORT` produced the same sentence as a confirmed reply, while the single-answer path on the identical outcome correctly said "delivery unconfirmed"; and a missing count reached the operator as Python's `None`, which reads in English as "none resolved" — the opposite of "the gateway did not say".

Deny-all is the **only** action the interface offers once two approvals queue. The design funnels the safety-critical case into the path that was hardened last, and nothing about the code said so: each path looked locally complete.

Fixed with one function, `read_answer`, returning a four-valued verdict both paths switch on, rather than a second correct copy. Twenty-two deliberate defects were injected one at a time into a disposable copy of the tree; every one produces a red test, including the five that classify an outcome differently on the two paths.

**Mechanism.** This is the rule already in this journal — *a sanitizer attached to one selection rule is not a boundary* — with different nouns. Two readings of one question do not stay equal; they drift, and they drift in whichever direction each caller's local logic makes convenient. Here both drifts pointed the same way: toward reporting that a denial had been applied.

The clip is worth recording too. `record_local_note` bounds an entry at `SYSTEM_LINE_CLIP` (120) and marks its cut, and `DELIVERY_NOTES["not_sent"]` is 121 characters on its own — so any headline prefixing it loses the tail. The deny-all line therefore drops the "how many were resolved" clause when delivery is unconfirmed: an unacknowledged call carries no count anyway, and the clause would only push the *reason* past the cut. Which half of a sentence survives a clip is a design decision, not a formatting one.

**Generalizable rule.** After hardening a path, ask which action the interface offers in the case the hardening was for — and check that action's path specifically. A rule enforced at one call site is a property of that call site; make it a function both call sites must go through, and prove the choke point by mutating it and watching both sides go red.

### A negative assertion about the screen is satisfied by a blank screen — and the screen was blank

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), from three adversarial reviews of the unit

**Evidence.** Every prompt control U8 shipped rendered at **zero content rows**. Driving the real `TalariaApp` under `run_test()` and reading `App.export_screenshot()`: for an approval offering `["once","session","deny"]` the question line was on screen and the three labels were each absent, with button content sizes `Size(width=8, height=0)`, `(9,0)`, `(8,0)`; an `Input` reported `(74,0)` and typed text never appeared. Identical at (80,24), (120,50) and (200,80).

The suite was green, and one test was green *because* of the defect. `test_a_hidden_bridge_masks_its_input_on_the_rendered_screen` asserted `CANARY not in export_screenshot()` — a claim an empty screen satisfies trivially. Mutating `password=self.row.kind in HIDDEN_KINDS` to `password=False` left the whole suite passing; so did emptying `HIDDEN_KINDS`, which failed only on `assert kind in HIDDEN_KINDS` — a parametrize literal compared against the constant it imports. Once the layout was fixed, a sudo password and an API secret would have echoed in plaintext with the suite still green.

Two more tests in the same family: `viewport_rows()` was compared against itself (`rows = app.viewport_rows()`, then every expectation moved with it — `return 1` survived, guard included, at `40 > 1`), and the approval click test reached into the DOM for the button and called `.press()` on it, which posts the message whether or not the widget occupies any rows. A real `pilot.click("#choice-0")` produced an empty dispatcher call list.

**Mechanism.** Two independent CSS-cascade faults, both the same misreading of Textual's specificity. Textual's `Button` declares its chrome as `border-top: tall` plus `border-bottom: tall` inside a `&.-style-default` block, and `Input` re-declares `border: tall` inside `&:focus`. Both selectors carry a class or pseudo-class, so they outrank a plain descendant selector: the `border: none` written in `PromptCard`'s own CSS lost the cascade, the two border rows survived, and `height: 1` left a content box of `1 - 2 = -1`, clamped to zero. The same fault in the composer made its editor three rows focused and one row blurred, so the entire stack above it jumped two rows the instant focus moved — which is why a real mouse click missed: traced directly, the buttons sat at `y=15` for the `MouseDown` and `y=17` for the `Click`. `compact=True` is the framework's own answer; its `-textual-compact` rules use `!important` and do win.

The testing mechanism is the more general one. A negative assertion about a screen — "the secret is not visible", "the value does not appear" — carries no information on its own, because the emptiest possible screen satisfies it. It only becomes evidence when something in the same test proves the screen was rendering at all. Twenty-two deliberate defects were injected one at a time into a disposable copy of the tree; before the rewrite the mask test caught none of the four that affect masking, and after it catches all four, because it now asserts one mask glyph per character of the value rather than the absence of the value.

**Generalizable rule.** Pair every "X is absent from the screen" with a "Y is present on the screen" in the same test, and make the positive assertion one the defect would break. The same rule with different nouns: assert against a *rendered* observation, never against the widget tree — `query_one(...).press()` proves a message was posted, `pilot.click(...)` proves the operator could have posted it. And when a value is derived from the layout, pin it to a literal at a named terminal size plus a second size, so no constant can satisfy it.

### Two of U8's own tests could not fail, and both compared a thing with itself

**Author.** v0.1 milestone-2, unit U8 (blocking prompts), from the unit's own mutation sweep

**Evidence.** Thirty-five deliberate defects were injected one at a time into a disposable copy of the tree, each one the exact fault a U8 test exists to catch. The first pass of nineteen left three survivors; two of them were defects in the *tests* rather than gaps in the sweep, and both are the shape this suite keeps producing:

1. **`test_each_bridge_answers_with_its_own_method_and_field` compared the mapping with itself.** It asserted `sent[0]["params"][RESPOND_VALUE_FIELDS[kind]] == answer` — reading the expected field name out of the same table the sender used to build the frame. Renaming `secret.respond`'s field from `value` to `answer` renames it on both sides: the gateway would receive a password in a key its handler never reads, `_respond` would store the empty string, and all four parametrizations stayed green. Fixed by transcribing the method and field as literals in the parametrize table, from the gateway's own handler registrations.
2. **`test_a_terminal_read_with_no_window_answers_the_visible_screen` compared the response with itself.** `answered["end"] == answered["total_lines"]` and `answered["start"] == max(0, answered["total_lines"] - rows)` are both computed from the answer, so a client that read "no arguments" as "from line 0" satisfies neither of the two clauses that matter. Fixed by computing the expectation from `transcript_view(app.state)` and adding the discriminating assertion — `start > 0`, which is false exactly when the whole scrollback was served.

The final sweep is thirty-five mutations against forty-two tests with no survivors, and every test that no mutation had reached was given one rather than assumed to hold — three were, and all three went red. A third survivor from the first pass was a genuine weakness of a different kind: `test_an_unavailable_projection_sends_nothing_and_says_so_locally` asserted that the failure line still contains "projection is unavailable" after `scrub_urls`, and the *constant Talaria prepends* already contained that phrase — so the scrub could eat the entire exception message and the assertion held. Worse, it was eating it: the combined line was 146 characters against `SYSTEM_LINE_CLIP`'s 120, so the exception's own words were being clipped away in the passing case too. Fixed by shortening the constant to a prefix that does not repeat the reason, and asserting on a phrase only the exception supplies.

**Mechanism.** All three have one root: the test took its expected value from something downstream of the code under test. A shared constant, the response object, and a prefix the production code adds are all "downstream" in the sense that matters — a defect propagates into them, so the comparison is satisfied by construction. The reason this is hard to see in review is that each looked like *avoiding duplication*, which is normally the right instinct; in a test the duplication is the assertion.

**Generalizable rule.** In a test, write the expected value out by hand from the authority — the spec, the source you are re-encoding, the protocol document — never by reading it from the code, from a shared table, or from the answer. If deleting the implementation would also delete your expectation, you have written a tautology. And when a test asserts that a message survives redaction, assert on words only the *original* message carries: a phrase the production code prepends is not evidence about anything.

### The in-flight guard was invisible until the renders were made consecutive, and the wire was never the thing it protected

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Evidence.** Terminal-read is dispatched from the render pass, so an obvious defect is answering the same blocking question once per 50ms tick until the reply lands. `TalariaApp._answering` guards that, and the first test written for it — four renders with `await asyncio.sleep(0.01)` between them, against a stub holding its reply open — passed identically with the guard deleted. Measured directly instead of inferred: with a sleep between renders, **1 dispatch guarded and 1 unguarded**; with the renders consecutive, **1 guarded and 4 unguarded**. The sleep let the spawned answer run, which cleared the prompt from the registry, which removed the row from the next projection.

**Mechanism.** Two guards sit on this path and they protect different things. The registry is what protects the *wire*: `respond_to_prompt` clears the prompt before the call goes out, so a duplicate dispatch is refused before it reaches a socket — under any schedule, which is why "exactly one respond on the wire" is an invariant rather than a race outcome. What `_answering` adds is that the duplicate is never attempted, and its observable trace is `rejected_responses` plus the "that prompt is no longer waiting" notice a self-inflicted refusal puts on screen. The unguarded run ends with three such refusals and that sentence in the composer, for a race Talaria caused itself.

Consecutive renders are not a contrivance either. The 50ms tick is not the only caller — `drain` and the U5 gate's forced checkpoints call `render_snapshot` directly from another task, which is the same arrangement that produced U7's render-lock defect.

**Generalizable rule.** When two guards cover one path, find out which of them your test is actually exercising before you believe it covers either. The way to find out is to delete each in turn and *count* the difference, not to check whether the assertion still holds — an assertion satisfied by the other guard is indistinguishable from one satisfied by the guard you meant to test. And when a test's precondition is a race, the thing that removes the race is usually the innocuous-looking `sleep` somebody added to make it reliable.

### `rejected_responses` was computed and thrown away, and only the assertion written first noticed

**Author.** v0.1 milestone-2, unit U8 (blocking prompts)

**Evidence.** `respond_to_prompt` returns `(new_state, accepted)`, and the refusing branches increment `rejected_responses` on the state they return. `TalariaApp.respond_live` called it, read `accepted`, and on a refusal returned early — discarding the returned state. The refusal worked: nothing was sent, and the notice appeared. The counter never moved, from any path, ever.

**Mechanism.** The counter is the only externally visible trace that the guard fired at all — the observable behaviour of a correct refusal and of a guard that silently does nothing are the same screen. So the one signal that could distinguish them was being dropped by the caller, in a function whose early return looked obviously right. It was found because the test asserted `rejected_responses == 1` before the handler existed; a test written after the code would have asserted on the notice, which was correct.

**Generalizable rule.** A function returning `(value, flag)` has two results, and a caller that reads only the flag has silently decided the value does not matter. Where the value carries a counter, that decision retires the counter. Assert on the counter, not only on the visible effect — the visible effect is what the code was written to produce, and the counter is what tells you the code took the path it claims.

### The "flaky test" was an unserialized renderer, and three plausible reproductions passed before one worked

**Author.** v0.1 milestone-2, unit U7 (found while running the project check)

**Evidence.** `tests/ui/test_transcript_bounds.py::test_mounted_widgets_stay_under_the_cap_while_content_stays_reachable` failed on `pane.rendered_lines == view.lines[pane.condensed_count:]` with **one line of skew** — `'line 38.3' != 'line 38.4'` at index 30 — in 2 of 12 paired runs and 2 of 9 whole-suite runs. The file already described the symptom as a test-harness timing problem: the `_drain` helper's docstring says the accounting assertions "fail roughly one run in three, and only under whole-suite load", and `_drain` forces a flush to suppress it.

**Mechanism.** Not a test problem. `TalariaApp.render_snapshot` has two kinds of caller, and only one of them is serialized. The coalescing timer runs on Textual's message pump and never re-enters itself; forced flushes — `TalariaApp.drain`, and every checkpoint in the U5 gate — run on whatever task called them. `TranscriptPane.apply` is a read-modify-write over `_top` and `_stable` spanning several awaits, so a forced flush that starts while a timer-driven pass is inside `apply`, over a *different* projection, leaves the pane holding a window the projection does not have. One line of skew is exactly what a single interleaved mount produces. Fixed with an `asyncio.Lock` around `render_snapshot`, uncontended in the ordinary path. Rate after: 12 of 12 clean.

**Three reproductions passed against the unfixed code before one failed**, and each failure taught the same lesson in a different disguise:

1. `asyncio.gather(render_snapshot(), render_snapshot())` — the first render stores its snapshot *before* it awaits, so the second finds `changed` empty and returns without entering `apply`.
2. The same, with the domain state advanced between them — better, but the first render had no mounting work (the pane was already current after `_drain`), so `apply` returned without ever yielding and the first finished before the second could enter.
3. Only when **both** renders had real mounting work, and the second started while the first was demonstrably parked inside `apply`, did the overlap appear: measured depth 2 unfixed, 1 fixed.

**Generalizable rule.** When a test is called flaky and the harness already carries a workaround for it, treat the workaround as the report of a defect nobody finished diagnosing. And a concurrency reproduction that passes is not evidence of correctness until you have measured the interleave you were trying to cause — count the overlap, do not infer it from the assertion.

### A guard against identifier reuse is untestable if the identifiers can never repeat

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Evidence.** KTD13 requires RPC replies to be correlated by `(connection epoch, request id)` rather than by request id alone, so a reply arriving late from a socket already declared dead cannot satisfy an identifier minted after reconnect. The obvious implementation pairs that key with a process-wide monotonic id counter — and with a monotonic counter the guard can never fire, because no id is ever reused. `talaria/transport/rpc.py` therefore restarts the id counter on every `open_epoch()`. `tests/transport/test_rpc.py::test_a_stale_epoch_reply_cannot_resolve_a_reused_identifier` asserts `second.id == first.id` before it asserts anything about the guard, and both epoch tests were confirmed to fail against a deliberately-broken correlator keyed on id alone.

**Mechanism.** The failure the epoch key prevents needs three things to coincide: a call in flight when the socket drops, a reconnect, and a *reused* identifier. A monotonic counter removes the third, so the code looks correct, the guard looks tested, and the guard is dead. Restarting per connection is also what a freshly dialled client would naturally do — one connection is in flight at a time — so the choice that makes the race reachable is the same one that matches the wire.

**Generalizable rule.** When a guard depends on a precondition your own code can make impossible, make the precondition *reachable on purpose* and pin it with an assertion inside the test — otherwise the guard is decoration and its test is a tautology.

### An RPC's "unknown" outcome has to reach the transcript as three different renderings, not one

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Evidence.** AE8 says a call interrupted by a disconnect is marked unknown rather than successful. Applying that literally at the UI produced two defects, both caught by writing the transcript assertion before the handler.

1. **An unconfirmed submit written plainly is a lie; written not at all it is a different lie.** If Talaria writes the operator's line as though it were delivered, the operator believes it was; if it writes nothing, the agent may answer a question that is nowhere in the transcript. `record_submission(..., confirmed=False)` writes the line *and* a separate `system` entry saying delivery is unconfirmed, and the composer is cleared — because leaving the text in the composer as well invites a resend, and a resend of a message that did arrive makes the agent do the work twice.
2. **An unconfirmed interrupt must not apply the cancelled state.** `cancelled` is sticky in this domain (it suppresses later deltas until the next `message.start`), so optimistically cancelling on an unknown outcome would silently swallow the rest of a turn that never stopped. Verified: forcing `interrupt_live` to cancel unconditionally fails `tests/transport/test_reconnect.py::test_an_interrupt_only_cancels_the_turn_when_the_gateway_agrees` with `assert 'cancelled' == 'streaming'`.

**Mechanism.** "Unknown" is not a severity between success and failure; it is a statement about *what is knowable*, and each caller has a different safe action under it. Submit's safe action is "record it and mark it"; interrupt's safe action is "change nothing and say so". A shared `if not outcome.ok:` branch would have given both the same one.

**Generalizable rule.** Where a three-valued outcome meets user-visible state, write the assertion about what the screen may claim before writing the handler — the second and third values are where the design decisions are, and a two-branch handler will quietly assign one of them to the wrong side.

### A pseudo-terminal test for "does not echo" fails two ways before it works

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Evidence.** R9 requires the interactive credential prompt not to echo. The weak version of this test asserts that the module references `getpass`; it passes against an implementation that references `getpass` and then calls `input()`. The real version drives a pseudo-terminal and searches the master side for the typed credential — and it took two corrections to become correct:

1. **`subprocess.Popen` with the pty slave as stdin hangs.** `getpass.getpass` opens `/dev/tty` first, and a child that is not a session leader resolves that to the *test runner's* controlling terminal, where the typed credential never arrives. `pty.fork()` makes the child a session leader with the pty as its controlling terminal, which is what makes `/dev/tty` the right device.
2. **Typing before the prompt appears proves nothing.** Until `getpass` clears `ECHO` through `termios`, the line discipline is still echoing, so an early write is reflected by the *terminal* and the assertion fires against the wrong cause. The probe waits for the prompt, then types.

Confirmed discriminating: replacing the prompt with `input()` makes `tests/transport/test_attach.py::test_the_interactive_prompt_does_not_echo` fail with the credential visible in the terminal transcript.

**Generalizable rule.** For a security property that a real device enforces, test against the real device — and when the test hangs or passes trivially, suspect the test harness's relationship to that device before suspecting the code.

### A rate measured over a 61-millisecond window is not a rate

**Author.** v0.1 milestone-2, unit U7 (live transport)

**Evidence.** AE16 asks the live path to meet KTD14's streaming thresholds on its own measurements. Firing 2,000 delta frames into the socket as fast as loopback allows produced **two** coalescing flushes in 0.0616 seconds, which divides to "32.5 flushes per second" against a ceiling of 25 — a failure reported by a measurement with no information in it. KTD14 specifies a fixed 60-second window for exactly this reason. The test now paces the frames over 1.5 seconds (shorter than KTD14's window, long enough that the 50ms coalescing boundary has fired ~30 times), asserts the elapsed window is at least that long before dividing, and separately asserts the coalescing property directly: 2,000 deltas produced fewer than 200 renders.

**Mechanism.** A ratio inherits the sampling error of its denominator. Below a few multiples of the timer period, the numerator is a small integer and one extra flush moves the result by tens of percent. Pacing the input also matches what the gateway actually does — Hermes coalesces per-token frames on a ~33ms timer of its own (`tui_gateway/ws.py`) — so the unpaced version was measuring loopback throughput, not the renderer.

**Generalizable rule.** Before asserting a threshold on a rate, assert that the measurement window is long enough for the rate to mean something; a threshold test that can be failed by scheduling jitter is a flake with a story.

### The diagnosis in the defect report was wrong, and both proposed fixes followed from it

**Author.** v0.1 milestone-1, closing the U5 gate failure

**Evidence.** QUEUED.md carried a P0 saying `TranscriptPane` desynchronizes because "a transient notice line appears mid-transcript and later disappears", and offered two remedies: reconcile the full window, or make notice lines non-transient. Replaying the stress corpus through the reducer and simulating the pane's index arithmetic in plain Python found 15 incidents where a line below the pane's stable floor changed. **All 15 were of one class, and it was neither of the two the report described: zero committed lines ever changed.** The first is frame 31, where the floor stood at line 1 while **zero** entries had been committed — the floor was entirely inside the streaming block.

**Mechanism.** The domain transcript is strictly append-only and entry text is immutable, so no line ever disappears. What moves is the **provisional streaming block**, which `transcript_view` places *after* the committed lines. Committing an entry while a turn is still streaming pushes every provisional line down by the length of that entry. The pane recorded its scan floor at the true divergence point, and two consecutive snapshots agree on a provisional line whenever the streaming text did not change between them — constant with multi-line streaming, since each delta only rewrites the last line. The floor advanced on that coincidence, onto lines that were about to move, and nothing looked at them again.

Neither proposed remedy would have worked. Reconciling the full window costs O(transcript) per 50ms tick, which is the cost KTD14 exists to bound. Making notice lines non-transient fixes nothing, because the notice lines were never transient — they are ordinary committed entries.

The fix is for the projection to publish the boundary rather than have the renderer guess it: `TranscriptView.committed_lines`, with `self._stable = min(stable, view.committed_lines)`. Truncation still uses the true divergence, so a streaming delta churns one widget rather than the whole block.

**Generalizable rule.** A defect report's *measurement* is evidence; its *mechanism* is a hypothesis, and the remedies it proposes inherit whatever is wrong with the hypothesis. Reproduce the mechanism before implementing the fix, especially when the report is your own.

### Correct reconciliation exposed two defects the incorrect one had been hiding

**Author.** v0.1 milestone-1, closing the U5 gate failure

**Evidence.** With the floor clamp in place the 600-frame test passed and content loss went to zero — and the full-scale gate still returned `fail`, on two checks that had been green before the fix:

| check | before the fix | after the floor clamp | threshold |
| --- | --- | --- | --- |
| peak mounted widgets, stress | 501 | **667** | ≤ 600 |
| content loss, stress | 0 of 11 | **1 of 11** | 0 |

At the failing checkpoint the pane reported **7,493 lines condensed out of a transcript that had only ever contained 4,454**.

**Mechanism.** Two independent defects, both masked by the first one.

1. **A window position was being inferred from an eviction tally.** `_condensed_count` incremented on every left-hand eviction and was *also* used as `_top_index`, the absolute index of the first mounted line. Those are the same number only if no line is ever evicted twice. Correct reconciliation evicts twice routinely: the provisional block is dropped from the right and re-derived, so lines cross the left edge again. The tally then exceeded the number of lines that had ever existed, the window sat at an index the projection does not have, and the pane rendered a wrong slice of a correct projection. The incorrect floor had hidden this by never re-deriving the block. Fixed by tracking `self._top` directly and deriving `condensed_count` from it — a position, which can fall when the window is re-derived further up, where a tally cannot.

2. **The cap was enforced after the mount, not before.** `apply` mounted the new batch and then trimmed, so the transient peak was `existing + batch`. With the floor wrong, batches were small; with it right, a tick that re-derives the whole provisional block mounts it in one go — 667 widgets against KTD14's ceiling of 600. Fixed by condensing from the top *before* mounting, so `len(current) - self._top <= mount_cap` holds at every instant. The pane's own test constant relaxed the bound to `2 * cap + 1` to accommodate the old order; it is now `cap + 1`, which is the claim actually being made.

**Generalizable rule.** When a fix makes previously-green checks go red, the first hypothesis should be that the checks were green *because* of the bug, not in spite of it. A defect that suppresses work also suppresses everything that work would have exercised.

### The fix for a credential leak corrupted the artifact, and the check that would have caught it could not reach the case

**Author.** v0.1 milestone-1 integration, from external review of the redaction boundary

**Evidence.** Closing a URL-userinfo leak by writing the redaction marker into the userinfo position produced `[redacted]@host`, which does not parse:

```
>>> urlsplit("http://[redacted]@cdp.example/")
ValueError: 'cdp.example' does not appear to be an IPv4 or IPv6 address
```

The frame-log header runs through `redact_url`, so a basic-auth endpoint corrupted the header of an entire recording. Separately, the equivalence corpus that is supposed to pin the KTD6 relation contained **zero** frames carrying a URL — 0 of 19 — and `compare_records` compared frame bodies with a flat equality that had no authorized-divergence path at all.

**Mechanism.** Two independent failures that arrived together.

The corruption: a bare `[` at the start of a `netloc` commits Python's parser to an IPv6 literal, and it then rejects the real hostname that follows. `urlsplit`/`urlunsplit` do not round-trip a `netloc` edited by hand — `netloc` has its own grammar, and the sentinel value `[redacted]` violates it. The output was inspected as a *string* (does the secret still appear? no) and never as a *URL* (does it still parse? no).

The unreachable check: the in-body URL redaction added earlier was a genuine KTD6 divergence, enumerated in the module docstring and nowhere the harness could see it. With no URL in any fixture frame, the harness could not exercise the divergence; with no frame-body allowance, it could not have permitted it. Its comment asserting that any frame-body redaction is "unexplained drift" had been false since that commit. The docstring's claim that the relation is "pinned by a test rather than drifting" was untrue for exactly the two entries most likely to matter.

**Fix.** Emit `%5Bredacted%5D`, which parses and is already the on-disk form of a redacted query value; three round-trip cases pinned, including IPv6-with-port. Fixture carries both divergent shapes; the comparator authorizes them by reason with its own independent expectation of a redacted URL, and eight attack cases pin the relaxation so the allowance cannot swallow an arbitrary frame difference.

**Generalizable rules.** Three.

1. *A security fix can be worse than the bug.* A credential in a header is a disclosure; a header nothing can parse is a destroyed recording, in an append-only artifact with no repair path. When hardening something that writes to durable storage, ask what the fix costs if it is wrong, not only what the leak costs.
2. *Anything that rewrites a structured value must be asserted to parse back*, not merely inspected for the absence of the secret. "The credential is gone" and "the result is still a URL" are different claims and the first does not imply the second.
3. *Reachability of a check is its own review target.* This is the fifth instance in one milestone of a check that looked like evidence and was not — the `peak_mounted` identity, `content_is_complete` comparing state to a function of itself, `mounted_count` reading its own bookkeeping, a credential fixture caught by the wrong mechanism, and a corpus with no URLs pinning URL redaction. Different causes, one shape: the check and the thing checked were not independent. Ask what input would make each check fail, then confirm that input is in the corpus.

**Worth recording about how it was found.** The bug surfaced while building a fixture to exercise a comparator change previously priced as too expensive to attempt. The cheap check that was nearly skipped found the expensive defect, and the pricing that justified skipping it was itself wrong. When a cost estimate is the only thing standing between you and a check, verify the estimate.

### A results doc argued against its own headline number, and its table came from a different run than its evidence

**Author.** v0.1 milestone-1 integration, from an external review of the gate

**Evidence.** `docs/analysis/2026-08-03-textual-validation-gate-results.md` published a memory slope of **0.33 MB per 1,000 frames** and extrapolated a million-frame session to "around 330 MB", as the stated input to whether transcript eviction becomes a milestone-3 requirement. Recomputed with the gate's own `_fit_slope` over the published series:

| fit | MB per 1,000 frames | one million frames |
| --- | --- | --- |
| all 12 samples | 0.337 | ~337 MB |
| excluding the final sample | 0.197 | ~197 MB |
| steady state | 0.109 | ~109 MB |

The final step alone contributes 21.31 MB over 2,636 frames — 59% of all growth in 5% of the frames.

Separately, the doc's RSS table read 90.02 → 125.62 while the evidence JSON it cites read 90.66 → 126.72. Two different gate runs, close enough to look like rounding.

**Mechanism.** Two failures that look nothing alike and are both about the relationship between a number and its basis.

The slope: the section *already contained* a qualification stating that the final jump is teardown rather than streaming and that the interesting figure is the earlier samples — then fitted across all twelve anyway. The prose and the arithmetic disagreed, and the prose was right. Nobody caught it because both halves were individually defensible; only reading them against each other exposes it.

The table: a number that cannot be traced to the artifact it cites survives every recomputation, because each side is internally consistent. Recomputing the slope from the doc's own table would have reproduced the doc's own answer and confirmed nothing.

**Fix.** Steady-state published as the headline with all three fits tabulated and the excluded sample named; extrapolation corrected to ~110 MB; table regenerated directly from the evidence JSON.

**Why the direction matters.** Over-reporting growth is conservative for the 300 MB *threshold* — it can only cause a false fail, never a false pass — so the verdict was never at risk, and the instinct is to file it as cosmetic. It is not conservative for the *decision* the number exists to feed: a 3.1x overstatement argues for eviction work the measurement does not support. A figure that is safe for the gate can still be wrong for the roadmap.

**Generalizable rule.** Two checks, both cheap. First, read a document's qualifications against its own headline: when a section explains why a number is misleading and then publishes it, the explanation is usually the correct half. Second, verify that a published figure and its cited evidence are the *same measurement*, not merely that each is individually correct — provenance drift is invisible to recomputation and outlives every review that only checks the arithmetic.

### A security rule coupled to a path string was disarmed by ordinary nesting, and its docstring claimed the opposite

**Author.** v0.1 milestone-1 integration, from an external review of the redaction boundary

**Evidence.** `talaria/recorder/redact.py`. Three defects, each putting a credential into an append-only, hash-chained frame log:

| shape | result before the fix |
| --- | --- |
| `{"method": "clarify.respond", "params": {"inner": {"answer": "..."}}}` | credential written verbatim |
| the same frame inside a batch, or under any wrapping envelope | credential written verbatim |
| `wss://%5Bredacted%5D@gateway.local/attach?x=1` | round-tripped whole, including in the frame-log header |
| `http://%5Bredacted%5D@cdp.example/` in a frame body | untouched — the URL check required a `?` before it would look |

**Mechanism.** Two independent causes. The deny-set — the rule covering `answer`, `value`, `text` and `password` on Hermes's four blocking bridges — was resolved once from the outermost object and then applied only where the walker's dotted path was *exactly* `params` or `params[...]`. That coupled a security decision to a string comparison on position, so every shape that moved the frame off the top level silently disarmed it. Those keys are deny-set-only by design: the key-name net is deliberately built not to catch `answer`, so nothing stood behind it. Separately, `redact_url` rewrote only the query and handed `parts.netloc` back to `urlunsplit` verbatim — and `netloc` is exactly where `user:password@host` lives.

The most instructive part is that the walker's docstring already claimed the property it lacked: *"a credential nested inside a batch or an unexpected envelope shape is still caught."* The walk did recurse; the deny-set did not travel with it. The test named `test_catches_a_credential_nested_at_arbitrary_depth` reinforced the false impression — its fixture's credential is under the key `token`, so it exercised the key-name net at depth and never the deny-set. A reviewer checking whether nesting was covered found a green test that said yes.

**Fix.** The method is re-read from each object that carries one and governs that object's own `params` subtree to any depth; only a method actually in the deny-set takes over, so an unrelated inner `{"method": "GET"}` cannot clear a context established above it. `redact_url` withholds the whole userinfo component — the username position too, since `https://<token>@host/` is an ordinary bearer form — and rebuilds `netloc` only when userinfo is present, so clean URLs stay byte-identical for the KTD6 comparison. The frame-body URL check no longer requires a query string.

**Outcome.** All four shapes withheld, verified end-to-end through the real writer; over-redaction controls unchanged (usage counters, harmless URLs, mixed-case hosts, IPv6 literals, percent-escapes). The live U2 corpus on this machine was scanned and is clean: 46 records, zero `devtools/browser`, zero userinfo, zero query-bearing URLs.

**Generalizable rule.** When a rule's scope is expressed as a position — a path prefix, a depth, an index — moving the data is enough to defeat it, and data moves for reasons that have nothing to do with security. Bind the rule to the object that owns it and let it travel with the walk. And when a docstring asserts a property, write the test that would fail if the property were absent: a test whose fixture is caught by a *different* mechanism proves nothing about the one being claimed, while looking exactly like proof.

**A second rule, from how the reachability was argued.** The reviewer rated this P1 partly because the pinned gateway has no JSON-RPC batch support — reasoning about the one path they had in mind. But `params.inner.answer` needs no batching; it is a plain frame with one extra level. *Reasoning about a single route the data might take is the same error the code made.* When a defect is that a rule is coupled to position, an argument about reachability that walks one position inherits the bug. Ask what class of shapes defeats the rule, not which known shape does.

**And a third, learned the hard way twice in one session.** A test written to pin a fix must be run against the *pre-fix* code before it is trusted. Two tests written here — one for the empty-entry hole in `content_is_complete`, one for the deny-set — initially passed against the unfixed implementation for unrelated reasons, and would have shipped as decoration. Keeping a verbatim copy of the old function and asserting `old=True, new=False` takes a minute and is the only thing that distinguishes a regression test from a comment.

### A skipped test is invisible inside a green run, so the standing evidence for parity had never run

**Author.** v0.1 milestone-1 integration, from an external review of CI configuration

**Evidence.** All five `@requires_ts_bridge` tests in `tests/recorder/test_equivalence.py` skipped in CI. The `python-check` jobs installed `uv` and never Node, so `node_modules/.bin/tsx` did not exist; the one job that did install Node ran `npm run check`, not pytest. `test_equivalence_over_the_synthetic_credential_corpus` — whose own skip message calls it *"the CI-standing evidence"* for the KTD6/R28 parity relation — had therefore never executed in CI. It passes when actually run, so the port does not diverge; the defect was never a wrong result, only an unrun proof reported as `353 passed`.

**Mechanism.** `pytest.mark.skipif` is the correct behaviour on a developer machine without Node and the wrong behaviour on the job that exists to prove parity, and one marker cannot tell the two apart. Nothing in the run distinguishes "6 skipped" from "6 passed" at a glance, and no summary line says which claim just went unverified.

**Fix.** Node and `npm ci` added to `python-check` — the leg that fails the run, not the informational Linux leg — and `TALARIA_REQUIRE_TS_BRIDGE=1` set for its pytest step, with a test that fails when the variable is set and the bridge is missing. Suite went from 371 passed with 6 skips to 382 passed with zero skips.

**Generalizable rule.** A conditional skip is an unverified claim wearing a green check. Where a test *is* the evidence for a stated property, make its absence fail somewhere: pin the environment that runs it, and assert that environment is present rather than trusting it. Count skips in CI as deliberately as failures.

### Four of seven gate measurements could not fail, and the one that mattered compared the projection with itself

**Author.** v0.1 milestone-1 integration, from an adversarial audit of the validation gate

**Evidence.** The Textual validation gate reported `pass` on all ten checks and was about to settle the framework decision for v0.1. An audit injected, into each check, the exact defect that check exists to detect:

| injected defect | what actually happened | what the gate reported |
| --- | --- | --- |
| removed the two `widget.remove()` calls | 4,455 widgets genuinely mounted, 7.4x the 600 ceiling | `mounted_widgets: 501`, pass |
| removed the condense-before-mount guard | 540 widgets mounted in one tick against a cap of 40 | `peak_mounted: 41`, test passes |
| made `TranscriptPane.apply` a no-op | interface rendered nothing at all, blank screen | `content_loss: 0`, pass |
| discarded 9 of every 10 inbound frames | 90% of the conversation destroyed | `content_loss: 0`, `frames_applied` still matched |
| scheduled a render on every frame | coalescing entirely defeated, 6,419 real renders | rate went *down*, pass |

**Mechanism.** Six of the seven measurements were counters the object under test maintained about itself; only resident-set memory was observed from outside. The decisive one was `content_is_complete(app.state, transcript_view(app.state))` — the projection compared against a pure function of the same state. Its own docstring warns that comparing the projection with itself "would pass no matter what", and both call sites did exactly that. `mounted_count` returned `len(self._widgets)`, a private deque the pane maintained and nothing reconciled against the real tree. `render_ticks` was incremented in a `set_interval(0.05, ...)` callback, so it was bounded by 20/s by construction and could never breach its own 25/s threshold.

Notably the *thresholds* were all honest — every constant matched the plan exactly, nothing was quietly loosened. The dishonesty was entirely in what was measured, which is much harder to see in review than a moved goalpost.

**Fix.** `mounted_count` reads `len(self.children)`; renders are counted in `render_snapshot` where a render happens; content completeness is compared against the pane's actually-rendered lines at a settled checkpoint; plus new checks for frame accounting, minimum sample counts, and a missing corpus path raising instead of silently dropping three of ten checks.

**Outcome.** The repaired gate failed immediately, on a real defect: `TranscriptPane.reconcile` desynchronizes when a transient notice line appears mid-transcript and later disappears, leaving 274 lines rendered against 275 projected with one line of conversation rendered nowhere. The run halted per the plan's unattended contract. The framework question is open again — not because Textual failed, but because the evidence that said it passed was measuring itself.

**Generalizable rule.** For every check in a gate, ask what value it is *capable* of reporting, and then go and produce a failing one. A check that has never been observed to fail, and cannot be made to fail on demand, is decoration — and a gate made of such checks is worse than no gate, because it converts an open question into a settled one. Prefer measurements taken from outside the thing measured; when the subject supplies its own numbers, something independent has to corroborate them.

### A key-name matcher normalized the names it was meant to canonicalize, and never looked at values at all

**Author.** v0.1 milestone-1 integration, from a direct probe of the redaction boundary

**Evidence.** `talaria/recorder/redact.py` is the boundary that guarantees credentials never reach the frame log on disk. Fourteen adversarial frame shapes were passed through `redact_frame` and then through `FrameRecorder` end to end, checking the file's raw bytes for a canary. Eleven were caught. **Three wrote the canary to disk**: a key named `ApIkEy`, a key named `api key`, and a credential URL under the innocuous key `url`.

**Mechanism.** Three unrelated causes behind one boundary.

- `_normalize_key` inserts `_` at every lower-to-upper boundary so that `accessToken` becomes `access_token`, which the anchored patterns need. Applied to an unusually cased name it does the opposite of canonicalizing: `ApIkEy` becomes `ap_ik_ey`, separators inserted mid-word, matching nothing.
- The patterns anchor on a `[-_]` separator class, so `api key` and `api.key` do not match. Only two of the plausible separators were covered.
- The walker tests key *names* and never inspects values. A frame carrying `{"url": "ws://host/api/ws?token=..."}` has no suspicious key in it, so the token was written verbatim — and KTD11 puts the attach credential in precisely that position, which makes it the likeliest shape to occur rather than an exotic one.

**Fix.** Match key names in a squashed form (lowercased, every separator removed) *in addition to* the camel-normalized form, since neither is a superset of the other. Check string values for absolute URLs whose query actually carries a denied parameter, and redact only those. Both are new divergences from the TypeScript reference and are enumerated in the module docstring, because KTD6's requirement is that the divergence be exactly listed, not that it be small.

**Validation.** All fourteen shapes now redact; the canary is absent from the file bytes. Over-redaction controls confirm `max_tokens`, `input_tokens`, `session_total_tokens`, `tokens_per_delta` and `maxTokens` are still preserved, and a harmless `?page=2` URL is recorded untouched. `uv run pytest` — 371 passed, equivalence harness included.

**Generalizable rule.** A normalizer applied to input it was not designed for can be worse than no normalizer, because it silently produces a well-formed value that is wrong. When a matcher canonicalizes before testing, probe it with inputs that are *badly formed rather than adversarially crafted* — odd casing and unusual separators — since those are what real systems actually emit. And a filter that inspects only names will miss everything carried in values; ask which of the two the credential's own protocol actually uses.

### A byte cap applied after the read bounds the display, not the memory

**Author.** v0.1 milestone-1 integration, from an adversarial review of the status runner

**Evidence.** `talaria/status/runner.py` documented a 16 KiB stdout cap and a 4 KiB stderr cap, and enforced both by slicing the result of `Process.communicate()`. `communicate()` reads until EOF. Measured directly: a status command of `sh -c 'exec yes AAAA...'` under a 2-second timeout drove the parent's resident set from **27.6 MB to 3030 MB — +3002 MB in 2.04 seconds** — while the declared stdout cap was 16,384 bytes. A command emitting a finite 512 MB document and exiting 0 returned `outcome=ok` after buffering all 512 MB. The status runner ticks on a timer, so this recurs every tick for as long as the command misbehaves.

**Mechanism.** The limits were applied at the point of *rendering* rather than the point of *reading*, so they answered "how much do we show" when the operator-facing promise was "how much do we hold". Nothing else bounded the read: not the timeout, which only caps how long the flooding continues, and not the row limit, which applies later still.

**Fix.** Read each stream in chunks up to `limit + 1` bytes instead of calling `communicate()`, and kill the process group the moment a cap is crossed. The `+ 1` preserves the existing `len(raw) > limit` truncation test exactly, so `oversize output is a bounded success` (R22) still holds — an endless writer now returns `ok` with `truncated=True` in about 10 ms and **+0 MB**, where it previously returned `timeout` after the full budget and +3 GB.

Two things went wrong in the fix itself and are worth recording. Reading both streams concurrently and waiting for both to finish deadlocks: once stdout stops being read at its cap the child blocks on a full pipe, so stderr never reaches EOF and the tick times out instead of reporting the bounded success it already has. The cap has to kill the group at the moment it is crossed, not after both reads return. Separately, sweeping the process group unconditionally in a `finally` introduced a worse bug than it fixed — `killpg` on an already-reaped child can land on a recycled pid, which surfaced immediately as `PermissionError: Operation not permitted` and would otherwise have been SIGKILL delivered to an unrelated process group. The group must be swept while the child is still unreaped, because until it is reaped the kernel cannot reuse its pid.

**Validation.** `uv run pytest` — 366 passed. The flood, orphaned-worker and descriptor-leak cases are pinned by new tests; measured after the fix: +0 MB on the flood, 0 surviving workers, 0.00 descriptors leaked per tick against a previous steady 2.00.

**Generalizable rule.** When a limit protects a resource, enforce it at the point where the resource is consumed, not where it is displayed. And when a fix involves signals or process groups, ask what the identifier means *after* the thing it names has gone away: a pid is not a stable handle, it is a number the kernel is free to reissue the moment the process is reaped.

### A file walk that skips symlinks disagrees with the import system, and the guard blesses the gap

**Author.** v0.1 milestone-1 integration, from an adversarial review of the ADR-0002 guard

**Evidence.** `tests/domain/test_boundary.py` enumerated the domain package with `_DOMAIN_ROOT.rglob("*.py")`. A symlinked subpackage placed at `talaria/domain/linked` — with its real contents outside the tree, importing `textual` — was fully importable (`talaria.domain.linked.evil` resolved and loaded), and the sweep never saw it: `2 passed`. The companion test that exists specifically to close enumeration holes made it worse by *approving* the directory, since the target does contain `__init__.py`. Two sibling holes had the same cause: a sourceless `.pyc` and a compiled `.so` dropped into the package are both importable and neither ends in `.py`.

**Mechanism.** `Path.rglob` does not descend into symlinked directories; Python's import system does. The guard was therefore answering "what source files are in this subtree" when the question it needed to answer was "what can the interpreter import from this package". Detection was never the weak point — every attack that put a forbidden import in front of the sweep was caught, including both spellings of the sibling-package regression the allow-list was built for. The weak point was the list of things handed to the sweep.

**Fix.** Walk with `os.walk(..., followlinks=True)` and match `importlib.machinery.all_suffixes()` instead of the literal `".py"`, which closes the symlink, `.pyc` and `.so` cases together. `Path.rglob(recurse_symlinks=...)` would be the natural spelling but does not exist before Python 3.13, and this project supports 3.12. The `__init__.py` companion test follows symlinks now too, for the same reason. Both attacks were replanted afterwards and both go red; the clean tree still passes.

**Generalizable rule.** When a check enumerates inputs by walking the filesystem, the walk is part of the check and needs attacking separately from the logic. Ask what the *consumer* of the list can reach — here, the interpreter — and enumerate against that definition rather than against a filename convention. A guard whose detection is sound but whose enumeration is incomplete fails silently and looks green, which is strictly worse than one that errors.

### A high-water counter sampled after the trim it is meant to police reports an identity, not a measurement

**Author.** v0.1 milestone-1 integration, from a CI failure

**Evidence.** `talaria/ui/transcript.py` maintained `peak_mounted` as the KTD14 gate's mounted-widget metric, updated at the end of `reconcile()`. The gate reported 501 against a ceiling of 600 and passed. On PR #11 the required macOS CPython 3.12 leg failed on an unrelated-looking assertion in `tests/ui/test_transcript_bounds.py::test_a_resize_storm_preserves_reflow_anchors_and_content`: `assert 49 <= (40 + 1)`, mid-stream, with a test cap of 40. That is a state `peak_mounted` said was unreachable — it had never once reported above `cap + 1`. Instrumenting `mount_all` directly measured post-mount counts of up to **51** against that same cap of 40, with 28 of 33 samples above `cap + 1`, while `peak_mounted` read **41**.

**Mechanism.** `reconcile()` mounts new line widgets and *then* trims back to the cap, awaiting in between. The counter was updated after the trim, at which point the invariant it was measuring had already been restored by construction — so it could not report a value above `mount_cap + 1` whatever the pane did. "501 against 600" read like a measured safety margin; it was `500 + 1`, an identity. The module's own comment argued that a transient the operator sees as a slow frame is the thing that matters and that "a snapshot after the fact cannot see" it — which is precisely what the counter was. The test suite could not catch this either, because three separate assertions checked the tight bound *against the counter*, so they were confirming the tautology rather than the pane.

**Fix.** Sample `peak_mounted` immediately after the mount and before the trim as well. The gate was re-run on the honest metric and still passes — 501 on the stress corpus, **507** sustained, against the unchanged 600 — so the verdict did not change, but the sustained figure is now a real measurement with 93 of headroom. The worst case does not materialize because a backlog larger than the cap is condensed before it is mounted. Tests now assert the two bounds separately: `mounted_count <= cap + 1` once settled, `<= 2 * cap + 1` mid-update.

**Validation.** `uv run pytest` — 359 passed; the two formerly-flaky tests pass 5/5 locally, and the gate re-run exits 0 with `verdict: pass`.

**Generalizable rule.** A metric that samples only where its invariant is guaranteed to hold measures nothing. Before trusting a threshold check, ask what value the instrument is *capable* of reporting — if a failing reading is unreachable by construction, a passing one is not evidence. Corollary: when a metric and a test assert the same bound, the test cannot validate the metric; something outside the pair has to observe it, which here was a loaded CI runner sampling at a moment the developer machine never hit.

### Assigning `self._closing` in a Textual `App` subclass hangs every Pilot test at teardown, and the traceback names nothing in your code

**Author.** v0.1 unit U5 — the replay-driven Textual shell

**Evidence.** `talaria/ui/app.py` briefly used `self._closing = True` in its own `shutdown_sources()` to stop the coalescing render tick. Every test using `async with app.run_test()` then hung — not at the assertion, at the *end* of the block — and `faulthandler` dumped only `selectors.select` → `asyncio.base_events._run_once`, with no Talaria frame anywhere in the stack. A minimal Textual app in the same session exited in 0.30 seconds, and a `TalariaApp` over an empty corpus hung, which located the fault in the subclass rather than in the framework or the corpus.

**Mechanism.** `textual.message_pump.MessagePump.__init__` sets `self._closing = False` as an *instance* attribute; `App` inherits it. Setting it to `True` tells the framework its own shutdown is already in progress, so `App._shutdown()` skips the work it would otherwise do and `_process_messages` never returns — `run_test`'s `await app_task` then waits forever. The name is never declared at class level, so a class-dictionary comparison cannot see it, and neither mypy nor ruff has any reason to object: assigning an attribute on `self` is ordinary Python. The same class of collision had already bitten once in this unit, when a coalescing-flush callback named `_flush` silently replaced `App._flush` (which flushes captured stdout).

**Fix.** Renamed to `_teardown_started`, and added `tests/ui/test_app_shadowing.py`, which parses `talaria/ui/app.py` with `ast` and fails the build if any name defined in the class body — or any `self.<name> =` assignment inside it — collides with something in `App.__mro__` or in `vars(App())`, unless it is listed in an explicit `DELIBERATE_OVERRIDES` set. Source parsing rather than `vars(TalariaApp)`, for two reasons: `_closing` is not in any class dictionary, and Textual's `DOMNode.__init_subclass__` injects `_reactives`, `_computes` and friends into every subclass, so the class dictionary is full of names the author never wrote.

**Validation.** `uv run pytest` — 359 passed in 41.8s, from a state where a single Pilot test could not finish inside 900 seconds.

**Generalizable rule.** When subclassing a framework class with a large private surface, treat the instance namespace as shared and check it mechanically. A name collision with a framework's *instance* attribute produces a hang or a silent behaviour change, never a clean error, and the check that catches it has to read the source — the collision is invisible to `vars()` on the class.

### A `Paste` event posted to a Textual widget inserts the text twice

**Author.** v0.1 unit U5

**Evidence.** `tests/ui/test_composer.py` asserts that a 400-line bracketed paste inserts without submitting. Posting `events.Paste(text)` to the `TextArea` produced 798 newlines instead of 399. Reduced to a five-line Textual app: `text_area.post_message(Paste("AB"))` yields `"ABAB"`, while `app.post_message(Paste("CD"))` yields `"CD"`.

**Mechanism.** `TextArea._on_paste` inserts the text and does not stop the event, so it bubbles to the `App`, which forwards it back down to the focused widget — which inserts it again. A real bracketed paste is delivered by the terminal driver to the `App`, so the doubling never happens in production; it is an artefact of addressing the widget directly.

**Fix.** Tests post `Paste` to the app, matching the real delivery path.

**Generalizable rule.** In a bubbling event system, post synthetic input where the real input enters — the top — not where you want it handled. Injecting below the real entry point can exercise a delivery path that production never takes, and here it would have hidden a genuine paste defect behind a passing test.

## 2026-08-02

### A test helper imported as `tests.x.y` collides with mypy's own `files = ["tests"]` scan the moment a `tests/` subpackage has no parent `__init__.py`

**Author.** v0.1 unit U6 — status-line runner

**Evidence.** `tests/status/test_runner.py` and `tests/status/test_process_contract.py` share one helper (`python_argv`, in `tests/status/conftest.py`) and import it with `from tests.status.conftest import python_argv`. Before this fix, `uv run mypy` failed with `Source file found twice under different module names: "status.conftest" and "tests.status.conftest"`, and only for that one file.

**Mechanism.** `pyproject.toml`'s `[tool.mypy] files = ["talaria", "tests"]` makes mypy compute each scanned file's module name by walking up through directories that hold an `__init__.py`, stopping at the first ancestor that doesn't. `tests/` itself had no `__init__.py` (only `tests/domain/__init__.py`, `tests/recorder/__init__.py`, and now `tests/status/__init__.py` did), so the scan named `tests/status/conftest.py` as top-level module `status.conftest`. The `from tests.status.conftest import ...` statement in the two test files asks mypy to additionally resolve an import named `tests.status.conftest` — a different qualified name for the identical physical file — which mypy reports as a collision rather than silently picking one. Every other test subpackage in this repo never triggered it because nothing else cross-imports between test files; each one only relies on pytest's implicit `conftest.py` fixture injection.

**Fix.** Added an empty `tests/__init__.py` so `tests/` is a real package and the whole tree resolves under one root (`tests.status.conftest`), matching the qualified name the import statement already asked for.

**Validation.** `uv run mypy` — `Success: no issues found in 46 source files`; `uv run pytest` unaffected (296 passed) since pytest's `rootdir`/`testpaths` behavior does not depend on `tests/__init__.py` existing.

**Generalizable rule.** If a test file does `from tests.<pkg>.<mod> import ...`, `tests/__init__.py` must exist — otherwise mypy's own file-list scan and that import statement disagree about the file's fully-qualified name, and the error surfaces as a confusing "found twice" rather than a missing-package message.

## 2026-08-02

### Two of Hermes's blocking-prompt bridges expire on the wire with no client handler, and approvals carry no request id at all

**Author.** v0.1 unit U3 — the ADR-0003 reconciliation-catalogue read at `7f4d15515`

**Evidence.** `tui_gateway/server.py:2989-2998` emits a `<bridge>.expire` event on timeout for all four blocking bridges it names — `secret`, `sudo`, `clarify`, `terminal.read`. The shipping terminal UI's event switch (`ui-tui/src/app/createGatewayEventHandler.ts:1174-1182`) handles exactly two of them, `sudo.expire` and `secret.expire`. Separately, `approval.request`'s payload at `:1130-1147` is `{description, command, choices, allow_permanent, smart_denied}` — no `request_id` — and `approval.respond` resolves by session key instead (`tui_gateway/methods_prompt.py:886-920`).

**Mechanism.** The gap is invisible from either side alone. Reading the client, the two handled expiries look like the complete set. Reading the gateway, the emit site looks like it has four listeners. `clarify.expire` is masked because Hermes recovers the same situation by a different route — a `tool.complete` for the clarify tool triggers an abandoned-prompt flush — and `terminal.read.expire` is masked because that bridge is desktop-only, so the terminal UI never sees it in practice. The approval finding is masked differently: a UI that shows one approval at a time never notices that it has no key to show it under.

**Fix.** Talaria routes all four expiries through one prompt registry keyed by `request_id`, and synthesizes a stable session-scoped key for approvals (`approval:<session_id>`) because only one approval can be outstanding per session on this protocol. Both are catalogued as rules RR-27 and RR-28 with named tests, so they are decisions rather than accidents.

**Validation.** `tests/domain/test_prompt_registry.py::test_every_bridge_expires_through_the_same_registry` and `::test_approval_gets_a_synthesized_session_scoped_key`, green in the U3 suite.

**Generalizable rule.** When re-encoding behaviour from a client, read the server's emit sites too — a client's handler list is evidence of what that client needed, not of what the protocol sends.

### A rule catalogue that is only prose rots silently, so the tests parse it

**Author.** v0.1 unit U3

**Evidence.** `docs/analysis/2026-08-02-hermes-reconciliation-rules.md` carries 38 rules in a markdown table whose last column names a test function. `tests/domain/test_reconciliation.py::test_every_catalogued_rule_names_a_test_that_exists` parses that table and fails if any named test is absent from `tests/domain/`; a companion test asserts the rule ids run `RR-01..RR-nn` with no gaps, so a deleted rule is visible rather than merely missing.

**Mechanism.** ADR-0003 names this failure mode precisely — "a missed rule produces a defect months later that Hermes fixed years earlier, and nothing in the codebase points at the omission" — and the same is true one step later: a rule that is catalogued and then never implemented looks identical in a diff to one that is catalogued and implemented. Prose cannot tell those apart. A parser can.

**Fix.** Every rule carries an explicit verdict (re-encode / re-encode with a change / drop) and a named test, including the drops — a dropped rule names the test that proves the drop is still deliberate, which is the only way "we decided not to" stays distinguishable from "we forgot".

**Validation.** The full domain suite is green with the catalogue in place; deleting a row's test name fails `test_every_catalogued_rule_names_a_test_that_exists`.

**Generalizable rule.** If a document is a precondition for code, make the test suite read the document.

## 2026-08-02

### `pkgutil.walk_packages` cannot see a module Python can import, so the ADR-0002 guard had a silent hole

**Author.** Code review of the v0.1 Python scaffold (segment 1)

**Context.** ADR-0002 — the domain core never imports the terminal framework — has exactly one enforcement mechanism: `tests/domain/test_boundary.py`. The first version enumerated domain modules with `pkgutil.walk_packages`, then asserted that no `textual.*` module appeared in `sys.modules` afterward. Both halves were wrong in ways that a green test run could not reveal.

**Evidence.** Against a synthetic package, a module at `pkg/session/handlers.py` with no `pkg/session/__init__.py` produced `walk_packages(...) == []` — the sweep listed *nothing at all* — while `importlib.import_module("pkg.session.handlers")` located and executed that same module. Reproduced in this repository: adding `talaria/domain/models/decode.py` containing `import textual`, without an `__init__.py` beside it, left the boundary test green. Separately, importing `textual` into the pytest process *before* running the committed test made it fail and accuse the domain package of a violation it had not committed.

**Mechanism.** `walk_packages` walks *packages*, and a directory without `__init__.py` is a namespace package it will not descend into by default — but Python's import system resolves the module anyway. So the guard's blind spot is precisely an ordinary omission: nobody notices a missing `__init__.py`, because imports keep working. The second defect is the mirror image — reading process-global `sys.modules` measures the whole pytest process, not the domain package, so the check breaks as soon as `talaria/ui/` lands and legitimately imports Textual.

**Fix.** The module list now comes from a filesystem walk of `talaria/domain/**/*.py`, a companion test asserts every directory under `talaria/domain` carries an `__init__.py`, and the import sweep runs in a subprocess so what it observes is attributable to the domain package alone. Falsified in both directions: the missing-`__init__.py` case now fails on the directory assertion, the packaged violation fails on the sweep, and a pre-imported `textual` in the pytest process no longer produces a false accusation.

**Generalizable rule.** When a single test is the *only* enforcement of an architecture decision, verify it fails on the violation it exists to catch — and check that its enumeration step sees everything the runtime does. A guard that enumerates differently from the import system is not a weaker guard; it is a guard with a silent hole, which is worse, because it reports success. Corollary: a check that reads process-global state measures the process, not the subject.

### An execution-spec `returns` field is a machine key list, and a passing validator did not prove the type

**Author.** Root-causing why every emitted unit carried a garbled return gate, on operator follow-up to the final doc review

**Context.** The v0.1 execution spec authored each unit's `returns` as a prose sentence ("Scaffold commit summary, check-command output, …"). The workflow emitter declares the field `list[str]` and treats each element as a JSON key name: the emitted unit prompt says "your FINAL message MUST be ONLY a single JSON object with the keys" plus the joined list, and the gate fails the unit if those keys are missing.

**Evidence.** The emitted workflow's U1 gate read `required: ["S", "c", "a", "f", "f", "o", …]` — the sentence's characters — because the loader runs `[str(r) for r in data.get("returns", [])]`, which iterates a string character by character when handed one. Yet `validate --require-receipts` reported the spec valid both before and after the fix. The doc review initially filed this as an emitter bug and recommended avoiding the workflow backend entirely (D28); reading the loader and the prompt-composition code showed the type contract was the emitter's all along.

**Fix.** All ten units' `returns` retyped from prose to snake_case key lists; the re-emitted workflow now carries sane schemas, prompts, and gates, and the launch-time re-emit reproduces them from the spec. The validator's failure to reject a string where a list is required is reported for the plugin repository.

**Generalizable rule.** A passing validator proves only what the validator checks — before filing a bug against a generator, read the type it declares for the field you fed it. And when a defect is attributed across a tool boundary, locate the exact line that misbehaves before deciding which side owns the fix; the wrong attribution here nearly cost the operator the execution backend they wanted.

### Review artifacts are repo files, and they arrive carrying their producer's context

**Author.** Reconciling an external doc review of the v0.1 requirements, at the operator's request

**Context.** An external `/doc-review` of the v0.1 requirements document left its durable artifact and four evidence receipts under `docs/reviews/`. The review itself was sound — fourteen findings fixed in place, and on reconciliation every protocol claim it introduced was verified against Hermes `7f4d15515`. But the artifacts were written from the reviewing workspace's perspective, where naming its own gate tooling, reviewer-model alias, and session identifiers is normal.

**Evidence.** The gate-status section named a private plugin repository's script path and a private reviewer-model alias, and the receipts carried local session identifiers; both referenced repositories were confirmed private via the GitHub API, while this repository is public and `docs/reviews/` is tracked. Nothing caught it at generation time because the private-context scan was a habit applied to documents this workspace writes, not to files another workspace delivers into it.

**Mechanism.** A review artifact is generated in the reviewer's context but committed in the target's. Anything the reviewer treats as ambient environment — tool paths, model aliases, session keys — becomes disclosure the moment the target repository is public, and the failure is silent because the files are correct, useful, and requested; nothing about them looks like a leak.

**Fix.** Identifiers were generalized with stable scrubbed tokens before the first commit, each edited file carries a scrub note, and the reconciliation artifact records before/after hashes, because scrubbed receipts no longer match the hashes they recorded — an accepted cost while the review gate is advisory. See the RC2 entry in the reconciliation artifact under `docs/reviews/`.

**Generalizable rule.** Run the private-context scan on every file entering a commit, whoever wrote it — externally-generated artifacts especially, because they embed their producer's environment rather than this repository's conventions. And when evidence files must be edited, record the before/after hashes somewhere durable, so the edit is itself evidenced rather than silent.

### A recommendation's fallback is a test of its reasoning, and this one failed it

**Author.** Promoting the framework analysis chain into ADRs

**Context.** Four analysis documents chose a stack, and the last of them switched the recommendation from TypeScript with OpenTUI to Python with Textual. The switch was argued on four newly-weighted constraints, three of which are about the **language** and not about any framework: the surrounding repositories are Python, Hermes core is Python, and the code will be predominantly agent-authored so a broadly-documented language matters. The same document named Go with Bubble Tea v2 as the fallback if Textual failed its validation gate.

**Evidence.** Those two positions cannot both be right. If the alignment constraints are strong enough to select Python, then a **framework** failing a **rendering** gate is not evidence against the language, and falling back to Go would discard three of the four reasons the choice was made. If the constraints are not that strong, they should not have selected the language. The document also contained its own tiebreaker, unanswered as an explicit empty item on the constraint list: must Talaria be a small native executable that runs without a managed runtime? The operator answered no, which removed the only advantage Go had that Python cannot match — and with it the fallback's entire justification.

**Mechanism.** The error is easy to make and hard to see because the primary choice and the fallback get written at different moments and are read as separate paragraphs. The primary is argued carefully; the fallback is often the runner-up from the previous ranking, carried forward without re-checking that it still answers the same question. Here the ranking had changed underneath it — Go was the fallback under the earlier weighting that valued native distribution, and it survived a rewrite whose whole point was that distribution no longer decided the outcome.

**Consequence.** [ADR-0004](../../platform-specs/04-architecture/adrs/0004-talaria-is-a-python-client.md) settles Python and retires the Bubble Tea fallback. This exposed something the analysis had hidden: **every candidate in the chain except Textual was in another language, so settling on Python leaves the fallback set entirely unevaluated.** Identifying at least one alternative Python presentation layer is now queued as a prerequisite of the gate rather than a contingency after it.

**Generalizable rule.** When a recommendation names a fallback, check that the fallback preserves the reasons for the primary. If choosing the fallback would discard the argument that selected the primary, one of the two is wrong, and the disagreement is load-bearing — it usually means a criterion is doing work in one paragraph that it is not doing in the other. The check costs one question and it is the cheapest audit available on any comparative analysis: _what would we lose by taking the fallback, and is that a thing we just said we needed?_

### A line count is not a reuse estimate — reading the file cut the estimate rather than confirming it

**Author.** Reading Hermes's gateway event handler to settle a scoring criterion, at the operator's request

**Context.** The language and TUI framework analysis scored "protocol-knowledge reuse from the existing Hermes terminal tree" at 5 points out of a possible 15, and attached a falsifiable condition: the score rises only if someone reads `ui-tui/src/app/createGatewayEventHandler.ts` and finds that reconciliation and error-recovery logic exceed 40% of it. The whole basis for the criterion existing at all was a line count — the file is 1,419 lines at Hermes `7f4d15515`, and nobody had opened it.

**Evidence.** The read was done in full. Reconciliation, ordering, and race logic is roughly 200 lines — about 22% of the file's 894 code lines and 14% of its total. The bar was not cleared. Three structural findings explain why:

1. **Only about a third of the file is protocol at all.** Roughly 310 lines are terminal theme and background detection with zero protocol content — and four of the file's five exports come from that block, imported by slash commands and config sync rather than by anything event-shaped. Another ~300 lines are Hermes product features (voice, wake word, billing, mixture-of-agents) that Talaria may never want.
2. **The reconciliation engine is in a different file.** `turnController.ts` is a separate 1,092 lines holding the streaming buffer, segment flushing, and interrupt handling. The handler delegates to it at more than twenty call sites; most of its 45 event cases are four to twenty lines of null-check-and-forward.
3. **The densest engineering in the file is a cost of the framework, not an asset.** A forced full redraw after every theme swap because the renderer's diff cache tears; a config fetch deferred out of handler construction to avoid React's "too many re-renders" guard in embedded PTYs; a submit deferred by a tick because React strict mode double-invokes updaters. A non-React stack inherits none of those problems and needs none of those lines.

**Mechanism.** The hard-won logic that _is_ protocol-shaped consists of **rules, not machinery** — "a late live event must never overwrite a terminal sub-agent status" is a two-line predicate; "never resurrect a sub-agent whose start was missed" is one boolean flag. Each cost a bug to discover and costs about a line to re-encode. The file's 22% comment density is the reason the transfer works: the lessons are written down, and a written-down lesson is portable in a way that a codebase is not. Reading the file **is** the reuse.

**Consequence for the analysis.** The read lowers the criterion rather than raising it, because the same knowledge is now available to every candidate stack equally. This weakens the strongest remaining argument for staying on TypeScript.

**Side finding.** Hermes's own client states the profile constraint in a comment at `createGatewayEventHandler.ts:965-967` — "the TUI is a single-profile process" — and acts on it by refusing to route a wake-word event belonging to another profile. That is a second, client-side witness for [ADR-0001](../../platform-specs/04-architecture/adrs/0001-talaria-is-a-standalone-client.md)'s narrowed conclusion that Talaria should expect one gateway connection per profile.

**Limit.** `turnController.ts` was not read, only its surface. If its reconciliation engine is less annotated than the handler, part of the reuse argument recovers there.

**Generalizable rule.** A line count measures a file's size, never its value to you — the two diverge most when the file is large, because large files accumulate concerns you did not come for. Before pricing a codebase as a reuse asset, read it and classify it by concern; the estimate that survives contact is usually a fraction of the estimate that motivated the reading. And when a piece of analysis states in advance what evidence would change its score, run that test before re-litigating anything else.

### The stack was never decided, and six weeks of Hermes drift is now a measured number rather than a worry

**Author.** Persisting the language and TUI framework analysis, at the operator's request

**Context.** The operator asked whether TypeScript/Ink had actually been decided, having noticed the project was building in it. It had not. A four-frame comparative analysis of Rust/ratatui, Python/Textual, TypeScript/Ink, and Go/Bubble Tea existed only in a gitignored working directory, and no ADR had ever been written.

**Evidence.** Two findings, both structural rather than incidental.

1. **The stack was inherited from a bootstrap commit under a framing the project has since abandoned.** Compatibility mode — being loadable by an unmodified `hermes --tui` — is the **only** row that changes between the two scoring framings in either scorecard. Every other row is identical. TypeScript/Ink's decisive advantage was that it alone could inhabit `HERMES_TUI_DIR`. [ADR-0001](../../platform-specs/04-architecture/adrs/0001-talaria-is-a-standalone-client.md) removed that mode from the product, and the analysis's own swing rule says that scores the criterion at zero. Nobody re-opened the stack question afterwards.
2. **Re-verifying the analysis against the running Hermes turned a hypothesis into a measurement.** The analysis was written against the six-week-stale fork. Re-read at `7f4d15515`: `createGatewayEventHandler.ts` is 1,419 lines, not 945 (+50%); its test suite 1,984, not 1,601 (+24%); the gateway defines 130 methods, not ~90 (+44%). The analysis had hypothesized "an ongoing drift-tracking tax" on protocol reuse without a rate. The rate is now roughly +80 lines per week on the handler alone.

**Mechanism.** A stale reference does not merely make numbers wrong — it can make an argument _look_ weaker than it is while hiding the reason to distrust it. Here the correction made the reuse asset 34% larger, which strengthens the case for staying on TypeScript, **and** revealed that the asset is a fast-moving target, which weakens the case for treating reuse as a reason. Both effects come from the same correction, and only one of them was visible from the line count.

**What did not change.** Roughly four-fifths of the scoring never touched Hermes at all — every claim about ratatui, Bubble Tea, Textual, upstream Ink, and the JSON-RPC library ecosystems was read from those projects' own repositories. Of the fifth that did touch Hermes, every substantive finding held; only magnitudes moved. So a full re-run was not warranted, and saying so is a decision that had to be defended rather than assumed.

**One claim got stronger on re-verification.** The analysis argued Ink cannot carry Talaria's rendering because two better-resourced teams both replaced it. The hardest evidence for that was not what it cited: `ui-tui/package.json:33` aliases the dependency as `"ink": "npm:@hermes/ink@0.0.1"`. Hermes does not use Ink. It uses its own fork wearing Ink's name.

**Fix.** The analysis is persisted at [docs/analysis/2026-08-02-language-and-tui-framework-analysis.md](../analysis/2026-08-02-language-and-tui-framework-analysis.md), scrubbed, with every Hermes-derived number and citation re-verified and an errata table at the top. **No ADR was written** — the operator asked to review and deliberate first.

**Generalizable rule.** An analysis that never becomes a decision record decays into a de-facto decision anyway, made by whatever the code already is. Persist the reasoning even when the call is not ready, or the next reader infers the call from `package.json`.

### Hermes's own TUI answers protocol questions the recorder structurally cannot, and reading it caught an over-redaction bug

**Author.** First live recording run, at the operator's prompting

**Context.** The plan was to settle protocol questions by recording traffic. Recording answers "what arrives"; it cannot answer "what does a client send", because a listener never sends. Hermes ships a working client — `ui-tui/`, 58,581 lines across 277 TypeScript files — which sends all of it.

**Evidence.** Two things fell out of reading it that recording could not have produced.

1. **The send-side vocabulary.** `ui-tui/src/gatewayClient.ts` exposes a generic `request(method, params)`, and its call sites name 32 distinct methods — `session.create`, `prompt.submit`, `model.save_key`, `shell.exec`, and so on. The gateway defines 130 methods in total, so the shipping client exercises roughly a quarter of the surface. That ratio is itself the finding: the protocol is much larger than its only real client uses.
2. **`model.save_key` sends an API key**, as `params.api_key`. It is not one of the four blocking bridges and is not in the deny-set. It was caught only by the key-name net — which is the net working as designed, but it proves credentials on this protocol are not confined to the methods named for them.

**Mechanism.** A protocol has two directions and a recorder attached to one end sees one of them. Prior art is the other end. The asymmetry is structural, not a gap in the tooling.

**What it cost to not have read it sooner.** Checking the net against real key names rather than invented ones exposed the reverse failure. The net matched `token` as a substring. Hermes has **seventeen** distinct key names containing "token" and exactly one — the bare `token` — is a credential. The other sixteen are usage counts: `input_tokens`, `output_tokens`, `max_tokens`, `tokens_per_delta`, `session_total_tokens`. The recorder was withholding all seventeen, destroying the token-accounting fields a fleet console exists to display, and marking every affected frame as redacted so a reader would distrust it.

**Fix.** The single substring regex became a set of anchored patterns, with keys normalized to snake_case first so `authToken` and `access_token` are one case. Tests now pin both directions using key names harvested from the gateway, not invented ones: five that must be withheld, ten that must survive.

**Generalizable rule.** Over-redaction is a failure, not the safe direction — it silently corrupts the data the corpus was built to study. And when integrating against a protocol, read its existing client before instrumenting it: the client is documentation of the half you cannot observe.

### Every source claim in this repository was read against a Hermes checkout six weeks behind the one actually running

**Author.** First live recording run

**Context.** The recorder was pointed at a real Hermes gateway for the first time. It attached and recorded correctly, but the run began by trying to start a gateway from the reference checkout, and that command did not exist there.

**Evidence.** Two different trees, both named `hermes-agent`:

| tree                                        | revision    | dated      |
| ------------------------------------------- | ----------- | ---------- |
| the reference checkout read for every claim | `f5382752f` | 2026-06-21 |
| the Hermes actually installed and running   | `7f4d15515` | 2026-08-01 |

Between them, `tui_gateway/server.py` was split into `methods_*.py` modules. Every `file:line` citation in this repository — ADR-0001's launcher evidence, the three-processes entry, the credential deny-set — pointed into a file layout that the running Hermes no longer has.

**Mechanism.** A stale checkout does not fail loudly. It answers every question fluently and plausibly, because it _is_ the same project — just an older one. Nothing about reading it feels like reading the wrong thing. The error surfaced only because a subcommand that exists in the running Hermes (`serve`) was absent from the old tree, and it surfaced by accident: the interpreter resolved `hermes_cli` from the working directory rather than from the installed package.

**What it cost.** The credential deny-set was derived from the old tree and had three of the four methods. Hermes calls them its four "blocking bridges" and groups all four as sensitive prompts in its own protocol test; `clarify.respond`, carrying the operator's free-text `answer`, was missing. Its key name defeats the key-name net, so it would have been written in full.

**Fix.** The deny-set now covers all four and is pinned to a named Hermes revision in a comment, with a matching test that enumerates the bridges as data. Same pin added to [the frame-log format](../formats/frame-log.md).

**Generalizable rule.** When citing another project's source as evidence, cite the revision, and confirm that revision is the one running. A checkout is a claim about a moment in time, and it goes stale silently. Where both a checkout and an installed copy exist, read the one that is executing.

### The gateway carries plaintext credentials on ordinary frames, so the recorder needed its deny-set on day one

**Author.** ADR-backlog ideation run

**Context.** Three separate analyses independently recommended building a raw protocol-frame recorder first, because a recorded corpus is language-neutral and settles the renderer question by measurement instead of argument. That recommendation was right, and following it naively would have written credentials to disk.

**Evidence.** Read directly from the gateway's `_respond` dispatch. The citation below is preserved as written because the entry above it is about how it was wrong: this was read from `tui_gateway/server.py` in a six-week-stale checkout, it lists two of the four blocking bridges, and in the running Hermes these live in `tui_gateway/methods_prompt.py`.

```
@method("sudo.respond")   -> _respond(rid, params, "password")
@method("secret.respond") -> _respond(rid, params, "value")
```

The plaintext sudo password arrives as `params["password"]` on an ordinary client-to-server JSON-RPC frame — the same connection a recorder captures. The request side is safe: `sudo.request` is emitted with an empty payload, so the exposure is entirely in the direction Talaria _writes_, which is exactly the direction "fire and observe" (survivor 7) requires Talaria to record. A grep of `tui_gateway/*.py` found no existing frame logging anywhere: Talaria's recorder would be the first thing that writes these frames to disk.

**Mechanism.** The danger compounds with the planned append-only hash-chained ledger (survivor 4). **A hash chain cannot be redacted — that is the entire point of a hash chain.** Removing a record afterwards either breaks verification for every record after it or requires re-chaining the tail, destroying the tamper-evidence that was the reason to chain. So the decision about what may be written is made once, at the first write, permanently. The window closes at the first session in which the operator answers a sudo prompt.

**Fix.** The redaction boundary was written before the recorder and before the socket client — `src/record/redact.ts`, with an explicit deny-set keyed by method plus a key-name net (`password|secret|token|credential|api_key|...`) that catches credentials on methods the deny-set has never heard of. Withheld values are recorded as first-class `redactions` entries with a path and a reason, so a reader sees a marked hole rather than clean-looking data. The connection URL's query token is stripped too. Format contract in [docs/formats/frame-log.md](../formats/frame-log.md).

**Validation.** Unit tests in `src/record/redact.test.ts`, plus an end-to-end run against a synthetic gateway emitting four distinct credential canaries — a `sudo.respond` password, a `secret.respond` value, an `api_key` on an unknown method, and a token in the connection URL. All four were absent from the resulting corpus; 7 frames recorded, 3 values withheld, 1 unparseable frame recorded as a hole.

**Limit of that validation, recorded later the same day.** The synthetic gateway emitted those canaries _inbound_, because the recorder only listens. Every one of the four blocking bridges travels _outbound_. The redaction logic is direction-agnostic and the tests are real, but no credential-bearing frame has ever been observed in the direction credentials actually travel. That gap closes when Talaria gains a send path, not before.

**Generalizable rule.** Before recording a protocol, read what the protocol carries in the direction you will be writing. Build the redaction boundary before the thing that writes, not after — for append-only or tamper-evident storage there is no "clean it up later," only "delete it all."

### "The gateway" is three processes, and the one you want depends on what you are asking for

**Author.** First full-product ideation run; corrected the same day by the ADR-backlog run.

**Correction.** This entry was first published saying **two** processes. That was wrong, and the error mattered: it under-applied its own generalizable rule by stopping at the first two it found. There are three, and the third is the one that carries the standalone integration path.

**Context.** The project direction assumed a phase that adds a typed Kanban adapter behind the TUI gateway. That phase would not have worked, and the failure would only have surfaced at implementation time.

**Evidence.** Re-verified 2026-08-02 against the Hermes that is installed and running, `7f4d15515`. The line numbers first published here came from a checkout six weeks older and were all wrong; see the correction below, which also overturns one of the claims outright.

1. `tui_gateway/server.py` — the terminal gateway. It registers **zero** Kanban RPC methods: no `@method("kanban.*")` anywhere in `tui_gateway/`. It speaks the session and conversation protocol, and there is no board surface to query through it.
2. `gateway/run.py:5432` — `class GatewayRunner(GatewayAuthorizationMixin, GatewayKanbanWatchersMixin, GatewaySlashCommandsMixin)`, which starts the Kanban dispatcher watcher (gated by `kanban.dispatch_in_gateway`) and hosts the HTTP API platform adapter.
3. `hermes_cli/web_server.py` — the dashboard, started by `hermes dashboard`. It mounts `@app.websocket("/api/ws")` at line 15609 and hands the socket to `handle_ws` from `tui_gateway.ws` **inside its own process**, gated by `_ws_auth_ok` (defined at line 14527, enforced at 15615) and `_ws_request_is_allowed`.

**Mechanism.** These are separate programs that share a name, not layers of one server. Connecting to the terminal gateway yields exactly zero board visibility no matter what the client asks for. And the "attach to a gateway you did not launch" path that [ADR-0001](../../platform-specs/04-architecture/adrs/0001-talaria-is-a-standalone-client.md) depends on lives in the **third** process — so it carries a dependency the first two do not: the dashboard must be running, and the connection is authenticated.

**And there is no capability endpoint to ask.** The product-shape ideation's survivor 3 cites `/v1/capabilities` as evidence that per-feature booleans are already published. That endpoint is real but it is on the **API server** — `gateway/platforms/api_server.py:1815` registers `GET /v1/capabilities` and `:2836` handles it, inside `GatewayRunner`. A grep of `tui_gateway/*.py` for `capabilit` returns **zero** hits in the running Hermes. **The terminal gateway publishes no capability surface at all**, so its capabilities cannot be asked for and must be inferred by probing. This is the same error one process further along: evidence gathered from one program, attributed to another.

**Fix.** Talaria names the seams separately in its own code and probes each independently at launch, rather than modelling "gateway connected" as one boolean. Sized against the original two-process version, survivor 3's probe set was one seam short; the real set is at least four, counting the pane manager's Unix socket. And the probe cannot rely on a capability endpoint for the terminal gateway, because there isn't one.

**Validation.** Every claim above re-verified by direct read on 2026-08-02.

**Correction, same day.** This entry originally validated itself with a live process probe that "found the terminal gateway and `GatewayRunner` both absent while four dashboards were running." That probe was wrong. A later probe found four `hermes -p <profile> gateway run --replace` processes — which _are_ `GatewayRunner` — running continuously since six days before the first probe. The first probe misread them as dashboards and then concluded the thing it was looking at was absent. The distinction the entry draws still holds; the evidence offered for it did not, and it was evidence pointing the opposite way.

**Correction, on re-reading the running Hermes rather than the stale checkout.** This entry claimed the terminal gateway "`grep -c -i kanban` returns `0`, and it has zero `from gateway` or `import gateway` statements." **Both halves are false in the Hermes that is running.** `tui_gateway/server.py` has 43 case-insensitive `kanban` matches, `project_tree.py` has 26, `methods_session.py` has 4; and `server.py` imports the `gateway` package four times (`gateway.config` at `:644`, `gateway.run` at `:1671`, `gateway.session_context` at `:2900` and `:2941`), with a fifth in `methods_session.py:1064`.

What is actually there is a **notification poller, not a board API**: `_KANBAN_POLL_SECONDS = 5.0` (`server.py:8677`) drives a poll of `kanban_notify_subs` (`:8834-8845`), and `_format_kanban_event_text` (`:8680`) renders one-line task events — completed, blocked, gave_up, crashed, timed_out — deliberately mirroring `gateway/kanban_watchers.py` so the wording matches. So the entry's conclusion, "connecting to the terminal gateway yields exactly zero board visibility," is **overstated**. The accurate statement is narrower and sharper: the terminal gateway pushes board _notifications_ and exposes no board _query surface_. A typed Kanban adapter still cannot be built behind it, which is what the decision rested on — but not for the reason originally given, and a reader who wanted only "tell me when a task finishes" would have been wrongly told to look elsewhere.

**Generalizable rule.** Before building an adapter behind a service, confirm the service exposes the _surface_ you intend to reach through it — not merely whether it imports, or fails to import, the subsystem behind that surface. An import proves coupling exists; only a registered method proves you can call it, and the two answers differ in both directions. A shared name is not a shared process — and having found two, keep counting.

## 2026-08-01

### Hermes already exposes two useful client boundaries

**Author.** Project bootstrap

**Context.** The project needed to decide whether a new TUI should call only an OpenAI-compatible endpoint, import Hermes internals, or use the existing Hermes TUI architecture.

**Evidence.** Public Hermes source areas include `ui-tui/`, `tui_gateway/`, and `gateway/platforms/api_server.py`.

**Mechanism.** The API server is the better portable run/session boundary, while the TUI gateway carries richer Hermes-native control-plane behavior. They solve different integration problems.

**Fix.** Talaria uses an API-first direction with an optional gateway adapter and typed adapters for non-chat surfaces.

**Validation.** The direction is documented in [the project analysis](../analysis/2026-08-01-hermes-tui-project-direction.md), with the initial prototype checks passing once dependencies are installed.

**Generalizable rule.** Do not mistake a generic chat protocol for a complete agent control-plane contract.

## 2026-08-03

### An assertion that cannot fail is the dominant defect shape in this suite, not a footnote

**Evidence.** U7's adversarial verification pass found five tests that pass for a reason other than the one they claim, each proved by breaking the code they nominally cover and watching them stay green:

| Test | What it claims | Why it cannot fail |
|---|---|---|
| `test_the_credential_never_reaches_argv` (`tests/transport/test_attach.py:220`) | the token never reaches a command line | reads the *pytest process's* `sys.argv`, which nothing under test writes. Adding a `dialed_url` field carrying the credentialed URL to `AttachSuccess` passed 99/99. |
| the module's "credential arrives as `?token=` and nowhere else" claim | the credential is in the query and nowhere else | `tests/transport/conftest.py` records only `request.path` and stores no handshake headers. Duplicating the token into an `X-Talaria-Token` header on every dial passed 99/99. |
| `test_reads_pause_at_the_byte_bound_as_well` (`tests/transport/test_reconnect.py:661`) | reads pause on the byte bound | its only assertion, `peak_queued_bytes >= 512`, is already implied by the loop it waited on, because `_enqueue` updates the high-water mark before incrementing `read_pauses`. Deleting `await self._reads_allowed.wait()` failed the *frame*-bound test and passed this one. |
| `test_each_transport_state_renders_a_distinct_line` (`tests/ui/test_live_wiring.py:201`) | four transport states render distinguishably | each expected fragment is a substring of its own state name, and `connecting` is a substring of `reconnecting`. Setting both notices to one identical string passed 99/99. |
| the two `runtime_checkable` protocol tests | a type satisfies `CredentialProvider` / `LiveDispatcher` | `isinstance` against a `runtime_checkable` Protocol is a `hasattr` check. `def acquire(self, a, b, c)` returning a string satisfies the first; `call = 42` satisfies the second. |

Milestone-1 remediated a sixth of the same shape: `test_the_key_name_net_catches_a_credential_nested_at_arbitrary_depth` (`tests/recorder/test_redact.py:192`) was renamed for what it actually pins, its docstring records why the old name misled, and the missing coverage was added beside it as `test_the_deny_set_survives_every_envelope_shape` (`:486`).

**The line numbers above describe the state at discovery.** All five were remediated in the same commit that records this entry, each replacement verified to fail against the defect its predecessor missed: the `sys.argv` sweep became `test_the_attach_outcome_carries_no_credential_anywhere` (traverses every string reachable from the outcome plus its repr; catches the `dialed_url` injection that passed 102/102 before); the query-only claim became `test_the_credential_arrives_in_the_query_and_in_no_header`, backed by a stub that now records every handshake header as a `(name, value)` list — repeats kept, because a dict would drop the duplicate `Cookie` a credential could hide in — and guarded against its own vacuous pass by asserting headers were captured at all; the backpressure test became `test_reads_pause_at_the_byte_bound_and_resume_at_half`, which now fails alongside the frame-bound test when the pause is deleted rather than passing beside it; and the distinctness test split into `test_the_four_transport_states_render_four_different_lines` (no notice empty, all four different, none contained *whole* inside another — containment is the property "connecting"/"reconnecting" violated) plus `test_each_transport_state_names_its_own_condition`.

The sixth, the two `runtime_checkable` protocol checks, is **not** remediated and is not a defect to fix: `isinstance` against a `runtime_checkable` Protocol is a `hasattr` check by language design and cannot verify signatures. The honest remedy is to stop reading those tests as evidence of conformance — they pin attribute presence, which is all they ever could.

**Mechanism.** All six share one structure: the assertion is a consequence of something the test already established, rather than an independent observation of the system. A canary sweep that reads its own process's state; a bound implied by the loop that waited for it; a fragment that is a substring of the name it came from; an equality re-derived from an equality just asserted. None of them is careless — each reads as a reasonable check, which is why they survive review. They fail only under the one question that distinguishes them: *what change to the production code would turn this red?*

**Why it is worse than a missing test.** A gap is visible in a coverage report and reads as work outstanding. An assertion that cannot fail occupies the slot where the real check would go and reports itself green, so nobody looks again. Five of these sat under a suite that a reviewer would describe as thorough — 99 tests over a transport whose headline claims were, in fact, unpinned.

**Generalizable rule.** A test is not finished when it passes; it is finished when it has been observed to fail against a deliberately broken version of the thing it covers. Where that is impractical, say so in the docstring rather than letting the green tick imply it. Name the test for the property it actually pins, not the property you wish it pinned — the U7 sweep was named for a claim three times broader than its one load-bearing assertion.

**The same shape reaches the harness, not just the assertion.** A check that imports the thing it checks must **fail** when the import fails, never skip. The out-of-band script written to verify the `describe_dial_error` fix resolves the function by name across three candidates and exits non-zero when none is found, because the fix was mid-rewrite and a rename was likely: had it died on `ImportError`, the run would have produced no failing case and read exactly like "no leak." A skipped check and a passing check are indistinguishable in a summary line. This is worth applying forward rather than only cataloguing backward — it was caught while the rewrite was in flight, not after a rename silently greened it.

**Three ways a claim presents as verified without being measured**, all three hit during this one review: a claim *adjacent* to verified things (the tree was measured clean, then reported clean minutes later while two agents wrote to it); a claim from a *reliable source* (a peer's finding taken as fact because their previous findings held); and a claim from *read source* — quoting the guard at `redact.py:263-266` and asserting how it behaves at runtime. The third is the most deceptive, because the citation makes it look measured: `urlsplit` turned out to be far more permissive than reading the guard suggested, parsing a trailing sentence into the query string rather than rejecting it. Reading a guard is not running it. A measurement also has an expiry — reporting one without saying when it was taken is the first variant in slow motion.

**And knowing a failure mode by name is not inoculation against it.** A fourth instance arrived inside a message describing the other three: an A/B comparison of wrapped versus unwrapped `git` output, run as two reads at different instants against a tree that two agents were actively writing to, producing a confident report of tool corruption (`1221` vs `1245` insertions, a line count off by one). The moving variable had been identified by name moments earlier, in the same message. Re-run back to back on a static tree, the two agree exactly. The rule that would have caught it is narrower and more useful than "verify your claims": **control the variable you already know is moving** — an A/B across a changing baseline measures the change, not the thing under test.

**A fifth variant, and the one that fooled two of us at once: an instrument that cannot see the variable.** Both the reviewer and the parent watched the tree settle by running `git diff --shortstat`, read a near-static number, and concluded the writing had stopped. `--shortstat` counts **tracked** files only, and the directory absorbing nearly all the work — `tests/transport/`, entirely new — was untracked. The gauge was structurally incapable of registering the change it was being used to rule out, and a blind gauge reads exactly like a stable one. It surfaced only when a test *count* moved (264 → 264 → 268) across runs the insertion count called identical. So: **confirm the instrument can observe the variable before trusting a null reading.** For working-tree state that means `git status --porcelain` including untracked entries, or file mtimes — never a tracked-only diffstat.

### A sanitizer attached to one selection rule is not a boundary

**Evidence.** `build_child_env` (`talaria/status/contract.py`) stripped the credential query from `TALARIA_GATEWAY_URL` inside the loop that forwards the known `TALARIA_*` variables, then ran the operator allowlist loop afterwards with no stripping at all. Because `is_suspicious_key("TALARIA_GATEWAY_URL")` is `False`, an operator who allowlisted that variable got the raw value written over the sanitized one, and the session token reached a spawned child process's environment:

```
allowlist=[]                        -> ws://127.0.0.1:9119/api/ws
allowlist=['TALARIA_GATEWAY_URL']   -> ws://127.0.0.1:9119/api/ws?token=<secret>
```

Reachable today through `talaria replay` with any status command configured. Fixed by moving the sanitizer out of the selection loop into `_sanitize(name, value)`, called from `_maybe_forward` — the one path every forwarded variable takes, whichever rule chose it. Pinned by `test_the_allowlist_cannot_re_forward_the_gateway_url_with_its_token` and a userinfo variant, so the test pins the sanitizer rather than one branch of it; moving the strip back inside the `TALARIA_*` loop fails exactly those two.

**Mechanism.** Two rules selected values for forwarding; only one of them was taught to clean. The cleaning was correct, well-tested, and simply not on the path the second rule took. This is the same shape as the `redact_url` findings in U7 and milestone-1: a redactor invoked where somebody remembered rather than a boundary everything crosses. It recurs because attaching the cleanup next to the code that motivated it is the locally obvious thing to do.

**Generalizable rule.** Put the sanitizer on the single choke point every value crosses, never on the branch that happens to have prompted it — and when auditing, enumerate the *egress surfaces* and ask which cross the boundary, rather than enumerating the sanitizer's existing call sites, which can only rediscover the places already thought about.

### A redaction record must be derived from bytes that changed, never from the decision to inspect them

**Evidence.** `redact_url` compared query keys against `URL_ONLY_DENIED_QUERY_KEYS` case-*sensitively* while `_redact_credential_url` lowercased when deciding whether to fire. So for `?Ticket=<secret>` the rule fired, `redact_url` returned the string unchanged, and `redact_frame` appended `Redaction(path='url', reason='url-credential')` anyway:

```
redact_frame({"url": "ws://h/api/ws?Ticket=CANARY"})
 -> frame unchanged, redactions=[Redaction(path='url', reason='url-credential')]
```

A recorded corpus asserted in its own redaction list that a value had been withheld while the credential sat in the frame body verbatim. `?Token=` was fine — only the two Python-only superset keys had the gap, and only against the shift key.

**Mechanism.** The record was produced by the *decision to redact*, not by the redaction. Those two agree right up until a rule fires and does nothing, which is exactly the case a case-sensitivity bug creates. Fixed on both sides: the key comparison lowercases like every other name rule in the file, `_redact_credential_url` returns `cleaned if cleaned != value else None`, and `redact_frame` will not append a record unless the bytes actually differ — belt and braces, because the corpus is append-only and a false attestation in it cannot be withdrawn later.

**Generalizable rule.** Derive the audit record from the observed change, not from the intent. A claim about what was withheld is worth less than nothing when it can be true of an unmodified value: the corpus's whole worth is that it is a faithful record, and an entry that lies about itself makes every other entry unfalsifiable too.

### A guard whose argument is derived from the value it checks can never fire

**Evidence.** `RpcCorrelator.resolve` exists to discard a reply that belongs to a dead connection, and its docstring names the failure precisely: *"`epoch` is the epoch of the connection the frame was **read from**, supplied by the reader loop. Passing the correlator's own epoch here would defeat the entire guard, which is why it is a required keyword."* The only production caller then did exactly that:

```python
self.correlator.resolve(frame, epoch=self.correlator.epoch)   # source.py, pre-fix
```

So `if epoch != self._epoch` was unsatisfiable for every frame the reader would ever ingest, and `stale_epoch_replies` was a counter production could not increment. Deleting the guard entirely left 85 tests passing; only a unit test that called `resolve()` by hand with a literal stale epoch ever exercised it. Fixed by storing the epoch at dial time (`_dial` keeps `self._connection_epoch`), capturing it beside the connection in `_read_loop`, and passing *that* through `_ingest`.

**Mechanism.** Making the parameter keyword-only was a real precaution against positional-argument confusion, and it worked — the caller supplies it by name, correctly spelled, and still defeats the check, because the value came from the object being guarded. A keyword requirement constrains *how* an argument is passed, never *where it came from*. The docstring's warning was accurate and was not enough, because prose cannot bind an argument.

**A second, related trap in the test.** The end-to-end reproduction could not be produced by hanging up the socket: `_ingest` is synchronous and the reader single-threaded, so nothing between `recv()` returning and correlation can open a new epoch — which is precisely why the defect was invisible. The test therefore performs, in order and by hand, the three correlator operations that `_handle_disconnect` and `call` perform, then has the stub deliver the epoch-1 reply. That is the *state* the guard exists for, reached over the real reader; the docstring says so plainly rather than implying a natural race was reproduced.

**Generalizable rule.** When a guard compares an argument against internal state, check where the caller gets that argument. If it can reach for the same field the guard compares against, the check is decorative — and it will read as covered, because the unit tests that supply the argument by hand all pass. Capture the value at the moment it is still independent (here: dial time) and carry it, rather than re-reading it at the point of use.

### The dialler is handed the only credentialed string in the system, so its exceptions are a credential surface

**Evidence.** `AttachTarget` is credential-free by construction — `from_url` strips the credential query, and `safe_url` additionally routes through `redact_url` so userinfo is withheld too. Exactly one string in the process carries the token: the return of `dial_url(credential)`, built for the call and never stored. It is handed to `websockets.connect`, and `InvalidURI.__str__` is `f"{self.uri} isn't a valid URI: {self.msg}"` — the URI it was handed. `describe_dial_error` interpolated `str(exc)`, so a single `http://` for `ws://` typo put the operator's session token into `LiveSource.last_failure`, the `on_connection` detail, and the composer notice on screen — and re-leaked it on every reconnect attempt, since `_dial` is reached from both the initial connect and the retry loop.

**Mechanism.** The docstring reasoned that the dialler "is never handed anything but the URL", which is true and backwards: that URL is the one credentialed value in the system. Everything the design does right — stripping at construction, redacting the property, never storing the dial URL — makes the exception path the *only* remaining surface, and therefore the one worth checking first rather than last.

**The obvious fix ships a worse bug.** Routing `str(exc)` through `redact_url` looks correct and passes a regression test written against the reproduction, because it does remove the token there. What it also does is delete the diagnostic: `urlsplit` is far more permissive than its scheme/netloc guard suggests, so when the message *starts* with the URL, `parse_qsl` swallows the trailing sentence into the value of `token` and redacting that key takes the explanation with it. Worse, the ordinary failures — `ConnectionRefusedError`, `TimeoutError`, DNS — carry no URL at all, fail the guard, and collapse whole to `[redacted]`. That is every routine "could not connect" message, and it is the common path. Behavior also depends on *where* the URL sits in the sentence, which disqualifies it as a boundary on its own.

The fix is a third primitive, `scrub_urls`, which redacts URL-shaped substrings in place and leaves surrounding prose intact, plus a literal pass over the credential just used. Redaction damaging the artifact it protects has now happened twice in this module — milestone-1's userinfo fix first emitted `[redacted]@host`, which `urlsplit` could not parse, corrupting append-only frame-log headers.

**Generalizable rule.** Test a redaction on both halves, always: the secret is gone **and** the message still says what went wrong. A single-half test certifies the regression. And when auditing, ask which values are credentialed *by construction* and follow those — here exactly one string was, and every surface it touched was a leak candidate.

## 2026-08-11

### A comment saying a claim was replaced is not evidence the code was removed

**Evidence.** An independent review of the unit B4 plan returned `BLOCKED` partly on the finding that
the replay gate's `interface_shows_everything` check "no longer exists", having been "replaced by the
two-part ownership proof (`content_is_complete` and `block_documents_are_owned`)", and cited
`tests/replay/test_gate.py:352-365` for it. That comment block says something narrower:
"`interface_shows_everything`'s original claim was one-line-one-widget, true only while every mounted
unit was a `TranscriptLine`... These tests prove the two-part ownership proof that replaced it." The
function is defined at `talaria/replay/gate.py:996` and called by the gate at `gate.py:1382`, two lines
after `content_is_complete`. Both checks run. A second agent, given only the mechanical job of
resolving every citation in the same document to a file and line, independently reported
`interface_shows_everything` present at `gate.py:996`, which is what settled it.

**Mechanism.** The comment is accurate and the misreading is a reasonable one: "the two-part ownership
proof that replaced it" leaves "it" to resolve to either *the claim* or *the function*, and the
sentence before it makes the claim the nearer antecedent only if read carefully. What made the error
expensive is the direction it pushed — the plan was already under-citing by naming one of the gate's
two settled-transcript checks, and the finding asked for the wrong one to be deleted rather than for
the missing one to be added. Acting on it would have removed a live check's name from the acceptance
evidence of a change that moves exactly what that check measures.

**A second, structural half.** The review ran on a reasoning-tier model and the citation check on a
cheaper one with no latitude to judge anything. The cheap mechanical pass is what caught the expensive
judgement pass's error, because resolving a symbol to a line has a right answer and interpreting a
comment does not. The pairing was chosen for cost, and its actual value turned out to be adversarial.

**Generalizable rule.** A finding that something was *removed* is a claim about a definition, so verify
it against the definition — `grep` for the `def`, and for its callers — never against prose describing
a change to it. Design comments narrate why something is the way it is and go stale in a direction that
reads as deletion. And when a document's factual claims matter, run a judgement reviewer and a
mechanical citation resolver over it separately: the one with no room to interpret is the one that can
falsify the other.

### A plan merged on `main` looks exactly like a plan waiting to be built

**Evidence.** The root session surveyed the release for an idle work slot, found
`docs/plans/2026-08-11-v0-3-unit-b4-unknown-event-flood-plan.md` present on `main` with no open pull
request against it, concluded unit B4 was planned-but-unimplemented, wrote a full implementation brief,
created a worktree and a branch, and launched an agent against it. Unit B4 had already shipped —
`unknown_event_repeats` is on `main` at `talaria/domain/state.py:172` and `platforms.changed` is in the
ambient list at `decode.py:120`, merged as pull request 60 roughly four hours earlier. The child
session was interrupted about ninety seconds in and its worktree and branch removed.

**Mechanism.** Two signals were read as one. *A plan file exists on the default branch* and *no pull
request is open for that unit* are both true of a unit that is finished, and both true of a unit that
is planned and idle — the states are indistinguishable from repository metadata alone. The signal that
does distinguish them is the code, and the signal that would have distinguished them for free is the
release's own child-session register, which already carried a `b4-implement` row naming pull request 60.
The register was read four minutes **after** the launch, while drafting a different edit, and that is
what surfaced the error. The child agent independently reached the same suspicion before it was stopped:
its last line was that `platforms.changed` was already in `_OBSERVED_ON_A_LIVE_GATEWAY` and it needed to
check whether that was on `main`.

**The shape this shares with three other failures in the same session.** A signal whose failure mode is
indistinguishable from success — a lifecycle wait that returns instantly, an empty check rollup that
reads as green, a pane blocked on a permission dialog that is perfectly still, and now an absent pull
request that reads as absent work. In each case the cheap proxy fails toward "proceed", and in each case
the fix was to require positive evidence of the thing itself rather than the absence of its
counter-evidence.

**Generalizable rule.** Before launching work against a unit, prove the unit is unbuilt by finding the
symbol its plan introduces missing from the default branch — not by observing that no pull request is
open. Absence of an artifact about the work is not absence of the work. Where a project keeps a ledger
of what shipped, read the ledger *before* dispatching, not while writing it up: a register that records
outcomes is only a control if it is consulted at the moment a decision is made.

## 2026-10-23 — Keep reference Cargo packages outside the workspace

The Rust reset keeps the handoff's executable reference slices as historical inputs.
The root workspace uses `exclude = ["docs"]` so Cargo invoked in a reference slice
resolves that package independently instead of rejecting an undeclared workspace member.
The acceptance check is `cargo metadata --no-deps --format-version 1` from the
handoff's Rust reference slice.

**Rule.** Exclude retained standalone reference packages from the product workspace;
verify Cargo from inside the reference package as well as at the repository root.

The reset also ends the Python/TypeScript recorder equivalence check because both
implementations leave together. P1-04's Rust recorder and raw-byte redaction tests
replace that guarantee, using the deny-set preserved at
`python-final:talaria/recorder/redact.py`
([roadmap](../handoff/2026-10-22-next-steps/07-roadmap-and-work-units.md#p1-04--recorder-and-replay-source)).

## 2026-10-23 — A scrubbed recording is not a protocol sample

**Evidence.** The prototype recording `reference-slices/rust/tests/fixtures/live_two_turns.jsonl`
was scrubbed: its `gateway.ready` lacks `skin` and `replay_epoch`, and its `runtime.describe`
lacks `skin` (`docs/handoff/2026-10-22-next-steps/units/P1-01.md`, section 2, item 7). The
handshake test `handshake_validates_ready_and_describe` (`crates/hermes-client/tests/connect.rs:2357`)
removes each field in turn ("no epoch", "no skin") and checks the outcome, and the live attach
against Hermes v0.22.4 (`4d04303818b6`) printed `LIVE_ATTACH_RESULT: PASSED` with the real frames.

**Mechanism.** Scrubbing removes fields to protect what a session held, so the recording no
longer shows which fields a real gateway always sends. A mock copied from it, or a decoder
loosened until it accepts it, agrees with the recording and disagrees with the gateway.

**Generalizable rule.** Build mocks from the pinned contract and the pinned server's source,
never from a redacted recording; treat a recording as evidence of order and timing only.

## 2026-10-23 — Every failed upgrade, including an unknown ticket, is HTTP 403

**Evidence.** `live_attach_unknown_ticket_is_refused_at_upgrade`
(`crates/hermes-client/tests/live_attach.rs:152`) sends a made-up ticket and accepts only
`ConnectError::UpgradeRejected { status: Some(403) }`; it passed live on Hermes v0.22.4
(`4d04303818b6`), settling the status the unit specification left to confirm.

**Mechanism.** The gateway refuses before it accepts the upgrade. A wrong peer, bad
subprotocols or an unknown profile closes with 4403, and an unknown, used or expired ticket
falls through to the dashboard route; the client sees HTTP 403 for all of them. The status
therefore cannot tell an expired ticket from a wrong profile or a restarting gateway, so the
error names the step that failed, not a cause.

**Generalizable rule.** When a server answers several refusals with one status, map the status
to "refused at this step" and keep any guessed cause out of the message.

## 2026-10-23 — Check the gateway's state before its served profiles

**Evidence.** `Endpoint::from_identify` in `crates/hermes-client/src/discovery.rs` returns
`NotReady` for `starting`, `draining` and `conflict` (lines 101-125) before it reads
`served_profiles` (line 164); the identify parsing tests in `crates/hermes-client/tests/connect.rs`
cover the `state starting` reply (line 308).

**Mechanism.** A starting Hermes gateway answers `identify` with empty `capabilities` and
`served_profiles`. Hermes checks the served profiles first, so a client that copied it would
report "this profile is not served" to someone who only has to wait a moment.

**Generalizable rule.** Validate the readiness of a reply before the data that readiness
gates; an empty list from a server that is not ready yet is not an answer.

## 2026-10-23 — Gateway mocks must preserve envelopes and ticket identity

**Evidence.** Issue #198's pre-build started from the independent red-test commit
`4ff5a7d`. Its direct endpoint-parser fixture was also sent as an unwrapped control reply,
although Hermes v0.22.4 (`4d04303818b6`, `gateway/control_socket.py:306-347`) wraps successful
results with `ok`, `protocol`, and the echoed request identifier. Several handshake success
fixtures also described a different temporary home from the one used to mint their ticket.
The implementation correctly rejected both shapes; the independent test author repaired the
fixture construction while preserving the tests and their negative assertions.

**Mechanism.** Compile-only stubs cannot expose a fixture that violates the protocol at a
later boundary. A pure parser's input is the inner result; a transport mock must provide the
whole reply. Likewise, a successful describe reply must use the exact profile identity that
the ticket binds, even when both identities are disposable temporary directories.

**Generalizable rule.** Build success fixtures from the same identity and envelope as the
request path. When a strict implementation rejects a fixture, compare both with the pinned
server before changing either. An annotated Git tag's object identifier is also distinct from
its peeled commit: Hermes v0.22.4's tag object begins `64dbae64747a`, while its code revision
begins `4d04303818b6`; a live-code comparison must use the latter.

## 2026-10-23 — A responder's successful write must survive task replacement

**Evidence.** Issue #199's channel uses separate reader, writer, and state-owner tasks.
A response can finish writing before the state owner reads its completion message. Closing
or replacing the writer during that interval must preserve the successful outcome. The writer
records successful transmission before announcing completion, and replacement aborts and joins
the old tasks before resolving outstanding answers. Cancellation still suppresses queued writes;
subsequent attempts after cancellation return `Cancelled`. Focused tests cover those races and
the rule that a failed write remains answerable.

**Generalizable rule.** Distinguish physical completion from receipt of its acknowledgement.
Do not erase terminal evidence while retiring a task. Likewise, count WebSocket control frames
as connection activity even though they do not pass through the JSON message decoder.

**Test-harness lesson.** Dropping `Pin<&mut Future>` does not drop its underlying future.
Cancellation tests must own the pinned future, and paused-clock tests must establish call
registration before advancing time. Property-test peers must drain requests from cancelled
calls before assigning the next reply. The independent test repairs retain all original test
functions and live-test ignores. Validation now uses the merged generated contract from
issue #196, with no temporary definitions or compatibility overlays.

A peer dropping its socket does not prove the client has observed the disconnect. Wait for
the inbound `Closed` notification before requiring a later call to return `NotConnected`;
a call accepted before that observation can correctly end with an unknown outcome.

## 2026-10-23 — Prompt identity follows the pinned string shape

**Evidence.** At Hermes v0.22.4, commit
`4d04303818b61bf3aa09278af48356315515965b`, `CanonicalPendingPrompt.prompt_id`
and the canonical approval/clarification events use strings. The issue's request
for an integer prompt id is a wording mismatch: `execution_generation` is the
integer. The reducer's `PromptKey` retains the pinned string id and generation.

**Rule.** Validate each part of a correlation key against the pinned wire type;
do not coerce prompt ids into numbers.


## 2026-10-24 — Hermes echoes the answer as `reasoning.available` at the end of a turn

**Evidence.** `crates/talaria-core/src/session/reducer.rs`, the `reasoning.delta` /
`reasoning.available` arm. On sessions with `source = "tui"`, Hermes v0.22.4
`agent/turn_response_intake.py:_relay_thinking` passes `reasoning.available` to the
structured progress callback with the first 500 characters of the assistant message's
content once the turn ends.

**Mechanism.** The event name says reasoning, but the payload is a copy of the answer
the client has already streamed. Treating it as reasoning sealed the open assistant
cell and added a reasoning cell holding a repeat of the answer. The reducer now ignores
`reasoning.available` when the turn already streamed reasoning, or when the open
assistant cell's text already begins with the payload's trimmed text.

**Generalizable rule.** An event's name is not proof of its content; before rendering a
summary event, check it against what the stream has already delivered in the same turn.

## 2026-10-23 — Complete source lines establish Markdown commit boundaries

**Evidence.** With pulldown-cmark 0.13.4, `Hello\n***` temporarily contains a
paragraph and a rule, but appending `bold***\n` makes one paragraph. The Markdown
stream therefore scans only newline-terminated source when deciding what to commit,
while rendering the entire pending source as its replaceable tail. A complete closing
fence can commit its own top-level code block; a nested fence cannot commit its container.
The stream tests check partial lines, nested fences, split carriage-return/newline
pairs, and equality with whole-document rendering across character-sized deltas.

**Rule.** Use complete source lines as evidence for irreversible Markdown output.
Keep separators with the following block so finishing a message adds no trailing blank.

## 2026-10-23 — Keep masked input owned until its response is written

**Evidence.** Prompt cards hold masked input in a dedicated wrapper around
`Zeroizing<String>`, preallocated to 65,536 bytes for at most 16,384 Unicode
characters. The wrapper has no formatting, cloning or serialization implementation.
Its intent reports only a character count when formatted and moves the buffer directly
to the response service. The service borrows that buffer while writing the response;
the value never becomes a reducer event. Zeroize 1.9.1 clears the entire string capacity
on drop, including bytes removed while editing. The secrecy tests exercise both typed
and pasted input across the screen, recorder, notices and response boundary.

**Rule.** Separate the value's lifetime from the card's visible metadata. Preserve a
single zeroing allocation until transmission or withdrawal, then drop it. A successful
socket write confirms transmission, while a peer-side assertion still needs a read
barrier. Replayed envelopes must also advance the mock's sequence counter before it
generates later settlement events.

**Dependency boundary.** The prompt service promotes the existing pinned Tokio
workspace dependency from test-only to normal use so concurrent denials can finish
within a bounded wait before an interrupt. It adds no dependency version and imports
no terminal library into the application crate.
## 2026-10-24 — A live recording opens with events that name no session

**Evidence.** `tools/bench/src/generator.rs`, `generate`. With the live-recorded
`plain-answer` and `tool-diff` templates, the generated long session held 1,000 cells
instead of 2,000: no tool cell survived replay.

**Mechanism.** The generator copied `session_id`, `replay_epoch` and the other identity
fields from the first event it saw. In a live recording that is `gateway.ready`, which
names no session, so nothing was copied: message events kept the `plain-answer` session
and tool events kept the `tool-diff` one, and the reducer dropped the second session's
events. The stamps now come from the first event that carries a `session_id`.

**Generalizable rule.** When splicing frames from several recordings into one stream,
take the identity fields from an event that has them and check that every spliced event
ends up in the same session; synthetic fixtures that start with a session event hide
this.

## 2026-10-24 — One frame per message lets a fast stream starve the keyboard

**Evidence.** `crates/talaria-app/src/app.rs`, the `run` loop. In two of ten live smoke runs
against `minimax-m3.1-flash`, Esc sent while about 200 counting lines were on screen did not
stop a "count from 1 to 2000" turn: the count reached 2000 with no interrupted notice.

**Mechanism.** The loop applied one message per wake-up and drew the screen after each, and
drawing re-renders the open assistant cell. When the model streams faster than a frame is
drawn, deltas pile up in the channel, the screen falls further behind the gateway, and a key
waits its turn behind them; by the time Esc was handled the turn could already be finished
on the Hermes side. The loop now takes every waiting key first, then up to 64 more ready
messages, and draws once for the batch.

**Generalizable rule.** In a terminal loop fed by a network stream, never pay one frame per
message: drain what is ready, keep input ahead of output, and draw once per batch.

## 2026-10-24 — A live preview must cost what it shows, not what it holds

**Evidence.** `crates/talaria-cli/src/run.rs`, `TuiScreen::draw` and `preview_text`. With the
debug build, the live smoke test's interrupt step failed: the screen showed about 200 numbers of
a 2000-number count while Hermes had already finished the turn, so Esc had nothing to stop. The
release build passed five runs in a row.

**Mechanism.** The live tail rendered the whole open cell as Markdown on every frame and then
showed only its bottom rows, so a frame's cost grew with the reply's length. Batching messages
per frame cut the number of frames but not the cost of each. The preview now renders the last
lines only (twice the viewport, at least 80), cut at a blank line when there is one; a code
fence or a table row keeps the cell whole, because their rows depend on lines above the cut.
A test compares the bottom rows of the cut and the whole rendering.

**Generalizable rule.** Bound a per-frame computation by what the frame displays; when the
input grows with the session, a debug build is where the quadratic cost shows first.

## 2026-10-24 — A model asked for an exit code rewrites the command it shows

**Evidence.** `tools/smoke/src/screen.rs`, `is_command_line`. The live smoke run's approval
prompt asks the agent to run `rm -rf .pytest_cache` and report its exit code. On the
`minimax-m3.1-flash` route the approval card showed `rm -rf .pytest_cache; echo "EXIT_CODE=$?"`
or `rm -rf .pytest_cache; echo $?` on five of six runs, so an exact match on the command never
found the card's command line.

**Mechanism.** Asking for the exit code invites the model to print it in the same shell call, so
the command Hermes asks to approve is the requested command plus an `echo` of `$?`. The check now
accepts the exact command or the command followed by `; echo` of `$?` or `EXIT_CODE`, and still
rejects a line that chains anything else with `&&`, `|` or a further `;`.

**Generalizable rule.** When a live check matches text a model produced, accept the variations
the prompt itself invites and reject everything else explicitly; an exact match turns a
harmless rewording into a false failure.

## 2026-10-24 — A resumed session's header can repeat the history it introduces

**Evidence.** `tools/smoke/src/steps.rs`, the resume step, and `screen::without_resume_header`.
A live smoke run failed with "token counts after resume: A 3 (first pane 2)". The session
list showed that run's session titled with token A itself (`tundra-4838`); other smoke
sessions were titled the same way, while most read like "Join cedar and 4417".

**Mechanism.** Hermes names a session with a model call over its first prompt, and Talaria
opens a resumed session with `── Resumed: <title> ──`. When the model's title is the
answer to the first prompt, the header holds one more copy of token A than the first
pane ever showed, so a whole-text count reads it as history printed twice. The resume
step now counts tokens with the header line removed.

**Generalizable rule.** When a check counts how often text appears in a screen, exclude
the lines the program writes about the content (headers, titles, notices); generated
metadata can quote the content it describes.

## 2026-10-24 — Erase-below at the origin can copy live rows into tmux history

**Evidence.** `crates/talaria-tui/src/terminal.rs` and its row-zero regression in
`tests/live_region.rs`. In tmux, `screen_write_clearendofscreen` treats erase-below
at column zero, row zero as a whole-screen clear and calls
`screen_write_scrollregion_history`. Repainting the live viewport can therefore
copy live rows into native scrollback without committing any history.

**Mechanism.** Clear row zero with erase-line, erase below from row one, then return
to row zero. Drawing, resizing, commits, overlay closing and restoration use this
sequence. Both terminal emulators must retain the same screen contents.

The smoke scrubber also needs to recognize a shell prompt's abbreviated scratch
path, such as a path containing `..` components. Its single-pass match consumes
the whole path ending in the generated scratch directory name before a shorter
home or temporary prefix can match. Removing trailing separators from directory
needles preserves the separator before child names such as `smoke-report.txt`.
`tools/smoke/tests/scrub.rs` checks the abbreviated form and repeated scrubbing.

Growing a fresh screen after a shrink can pull back only the rows actually
scrolled into history. A 30-to-20-to-40-row resize with nine history rows must
pull nine rows, not twenty; otherwise clearing starts below the old live tail.
`tests/scrollback.rs` reproduces this with fifteen committed lines and thirteen
live rows. Track known history and live rows spilled above row zero, while
preserving the existing behavior when startup history is unknown.

**Generalizable rule.** Test terminal control sequences against the multiplexer
as well as emulators, and scrub the path forms a shell actually displays.

## 2026-10-24 — Narrowing a live region adds rows before the resize handler runs

**Evidence.** A simultaneous width and height shrink in tmux reflows full-width
composer borders before the application handles the resize. An emulator check
at 100 columns and 30 rows with three wide live rows reproduced a clear starting
three rows too low after shrinking to 80 columns and 20 rows. Alacritty's history
pullback on regrowth differs from tmux; the regression in
`crates/talaria-tui/tests/scrollback.rs` therefore checks writer geometry directly.

**Mechanism.** Count the extra wrapped rows in the cached frame when moving the
viewport top, while cursor and history accounting still follow the height
change. Keep only the last six rendered streaming-tail rows so the live region
has room for width reflow in the smaller pane.

**Generalizable rule.** Leave resize headroom in live output and account for
physical reflow before clearing its old position.

## 2026-10-24 — Finite headless turns need raw admission evidence

**Evidence.** Issue #235 verifies Hermes v0.22.4 (`4d04303818b6`),
`gateway/session_finite.py`, `gateway/session_controls.py`, and the generated
contract. A finite submit carries exactly the session, text, submission id and
`finite: true`; it preserves the gateway's default denial policy.

**Mechanism.** The closed `MessageCompletePayload` schema omits admission and
outcome fields that the gateway publishes. Read the recorded raw event payload
to correlate our admission and judge its outcome. The shared session projection
also omits pending admission rows, so the headless adapter refreshes the raw
snapshot with a read-only resume after opening or recovery.

A queued cancel can settle before its reply. A `stale_generation` refusal means
the admission started; recover only its generation before interrupting. Never
resend an unknown submit or interrupt whichever turn happens to be current.

Initial live acceptance exposed a narrower gateway safety boundary: the recursive
delete was blocked, but the model then used separate file and directory removal
commands. The finite flag preserves the gateway's policy; it does not prove that
every equivalent command will be denied. The probe now asks for the exact command
once, explicitly forbids alternatives after denial, and still requires the actual
terminal attempt and blocked result in its recording. Manual acceptance also
makes the fixture directory read-only before the attempt. The live suite and
manual scenario then pass with the marker intact and no approval question.

Coverage on this host uses Homebrew's versioned LLVM tools matching the LLVM
version reported by `rustc -vV`, supplied through `LLVM_COV` and `LLVM_PROFDATA`.
The generic formula alias need not exist even when compatible tools are installed.

**Generalizable rule.** Preserve admission identity through completion, cancel
and recovery; use raw extension fields where a generated projection loses them.

## 2026-10-24 — Model changes need complete typed receipts and monotonic fences

**Evidence.** Issue #230 checks Hermes v0.22.4 (`4d04303818b6`), its mutation
writer, deferred-pick drain and configuration handlers. Fence refusals carry the
current revision and execution generation in their data. Adopt each number only
when it increases, then retry once with a new request id. An unanswered request
must retain its original id, payload and fences for an explicit identical retry.

**Mechanism.** Typify discards undeclared receipt fields even when the upstream
schema says `additionalProperties: true`. Projecting this result with an empty
schema for extra properties preserves the complete receipt in a flattened map.
The generated model-options parameters also omit false optional flags, so a
profile catalogue request contains only the documented explicit-list flag.

The reasoning configuration key is handled by Hermes although its generated
description omits it. A busy effort mutation falls back once to a session-scoped
configuration write, omitting scope and confirmation options entirely. Hermes
holds the effort until the turn ends and applies it before a deferred model pick;
Talaria keeps no competing pending-effort queue. A repeated old-model information
event does not prove that the deferred switch settled.

Hermes accepts an unknown model at session creation, so saved choices need a
profile catalogue check before create. A typed refusal carrying saved fields
retries once without those fields; a lost reply follows the existing exact retry.
Runtime profile identifiers are homes rather than display names; reuse the
resolved public name or apply Hermes's named-profile-home rule before looking up
per-profile defaults. Saved-file codecs stay pure; the application owns reading,
private permissions and atomic replacement.

The live provider-refusal check also showed that committing a notice below a
full-screen overlay hides it until the overlay closes. Row refusals therefore
remain in the transcript and appear as a wrapped picker banner, with the
selected row and effort footer still visible.

**Generalizable rule.** Test typed round trips and exact request keys against the
owner's actual behavior, and keep retry identity separate from current fences.
## 2026-10-24 — A final cell inserted before a streaming one must move every stored cell index

**Evidence.** Shell and side results for #225 are inserted at `final_prefix_len()` by
`SessionState::insert_final` (`crates/talaria-core/src/session/state.rs`), so they commit at once
above a reply that is still streaming. The reducer keeps cell positions in `assistant`,
`reasoning`, `tools`, `prompts` and `turn_start`. With the insert alone, every side test passed,
but a `message.delta` arriving after a shell cell landed looked up the stale assistant index,
found the shell cell and was dropped: `streaming_reply_and_tool_keep_their_cells_after_a_side_cell_lands`
in `crates/talaria-core/tests/side_reduce.rs` read `["live"]` instead of `["live and more"]`
until `insert_final` shifted those indexes.

**Mechanism.** A pending cell would block every later commit, because the commit ledger writes
only the longest final prefix, so a side result goes before the first unfinished cell instead of
at the end. Everything the reducer remembers by position at or after that point moves one place.
The reducer writes through a stored index only when the cell there has the expected variant, so a
stale index fails silently rather than panicking. A second hazard sits outside the client: Hermes
serves one connection's requests one at a time (`tui_gateway/ws.py:103`, `:476-488` at the pinned
commit; only `session.context_breakdown` runs beside the lane), and `shell.exec` awaits its
subprocess inside the handler for up to 30 seconds (`gateway/session_shell.py:18`, `:54`), so a
running `!` delays a later interrupt or approval on the same socket while events keep flowing.

**Generalizable rule.** When a list that other state indexes into gains a mid-list insert, shift
every stored index in the same helper, and test a write that arrives after the insert.

## 2026-10-24 — A colour map typed as strings rejects the null an unquoted skin colour becomes

**Evidence.** For #227, `serde_json::from_value::<hermes_contract::schemas::SkinPayload>` on
`{"name": "default", "colors": {"ui_accent": null}}` fails with `invalid type: null, expected a
string`, while the planning record had said such a colour decodes cleanly. The generated
`SkinPayload` types `colors`, `light_colors` and `dark_colors` as `HashMap<String, String>`, and
`hermes-client`'s handshake decodes `runtime.describe` into `RuntimeDescribeResult`
(`crates/hermes-client/src/connect.rs`, `HandshakeError::BadDescribe`), so one such colour fails
the launch.

**Mechanism.** YAML reads an unquoted `#FFD700` as a comment, so a skin file that writes one sends
`null`; Hermes only logs the contract violation outside strict mode and puts the `null` on the
wire. Talaria's own skin code reads the describe `skin` as raw JSON and skips non-string colours
(`Skin::from_value`), but the typed handshake decode runs first.

**Generalizable rule.** Settle a "this decodes" claim by decoding a sample through the real type,
not by reading the schema it was generated from.

## 2026-10-24 — A tall first live region scrolls committed lines off a short emulator screen

**Evidence.** `crates/talaria-tui/tests/theme_snapshots.rs` committed three Markdown lines, then
drew a 4-row live region, on a 12-row `vt100` screen. Created with a first live height of 10, the
terminal left two history rows, so the heading scrolled out of the partial scroll region and the
test could not find it; a first height of 4 kept all three lines on screen.

**Mechanism.** `InlineTerminal::new` reserves its first live height before the first draw sizes
the region, so lines committed before that draw are placed above a region of that height. `vt100`
keeps no history for rows scrolled out of a partial scroll region.

**Generalizable rule.** In an emulator snapshot, start the live region at the height it will be
drawn at, or read committed lines through a harness that keeps scrollback.

## 2026-10-24 — A key map with two contexts needs a context-aware lookup

**Evidence.** `KeyMap::resolve` in `crates/talaria-tui/src/keys.rs`; the transcript actions
added to `Action::ALL`; the composer regression in `crates/talaria-cli/tests/cli_process.rs`,
where the typed line lost its `t`, `n` and its spaces because the transcript had bound them.

**Mechanism.** The lookup used to walk every action and return the first chord that matched, so
one map could only serve one screen. The transcript added plain letters (`t`, `n`, space, `g`,
`j`, `k`, `b`, `q`) as its own chords, and the composer, which asks the same map, found the
transcript action first and never typed the character. The lookup now takes the context and only
considers the actions of that screen, and the conflict check reads the same context. The
transcript's own key is read in the transcript context, so a plain letter may open the
transcript; the composer refuses a plain letter for its own actions, because that would stop
the key from typing.

**Generalizable rule.** A shared key map with more than one screen needs the lookup to name the
screen; a first-match lookup over every action lets the newest screen swallow the oldest
screen's typing.

## 2026-10-24 — A case fold that changes the byte length needs character offsets

**Evidence.** `fold` and `find_all` in `crates/talaria-tui/src/pager/search.rs`; the property
test `prop_find_all_equals_naive_scan` in `crates/talaria-tui/tests/pager_prop.rs`, which
compares every match with a character-by-character scan.

**Mechanism.** Folding one character at a time keeps the count of characters, but not the count
of bytes: `Ⱥ` (two bytes) folds to `ⱥ` (three bytes), and `ẞ` (three bytes) folds to `ß` (two
bytes). A search that reported byte offsets would point at the wrong place for those two
characters, and a search that folded the whole text with `str::to_lowercase` would change the
count of characters, because `İ` folds to two characters. The index therefore keeps the raw and
the folded text, matches on the folded text, and converts every byte offset to a character
offset in one pass.

**Generalizable rule.** When a text transform is not one byte to one byte, report positions in
characters and convert them in a single pass; a per-match conversion turns a fast search into a
quadratic one.

## 2026-10-25

### The truncated-history flag lives on the first row of the resume reply, and only there

**Evidence.** `SessionState::history_truncated` in `crates/talaria-core/src/session/state.rs` and
its reader in `crates/talaria-core/src/session/snapshot.rs`; the flag's own deserializer in
`crates/hermes-contract/src/overrides.rs`; the test in
`crates/talaria-core/tests/session_history_truncated.rs`.

**Mechanism.** Hermes keeps the stored history of a session's compaction lineage in the resume
reply. The live rows are never dropped; the archived rows that fit in what the live rows leave of
the three-mebibyte reply budget are added, and when that budget left older archived rows out,
Hermes sets `archived_truncated` on the first row of `messages` and on no other. The display
rows are rebuilt from a fixed key list and carry neither that flag nor the archived marker, so
the flag has to be read from `messages[0]` before the display rows are chosen. The value is the
JSON boolean `true` and nothing else: a string, a number, or an absent key all mean that the
reply did not say so. When the lineage is over the gateway's own resume cap the reply holds only
the live rows and no flag at all, so no banner can be shown for that case.

**Generalizable rule.** A flag that one server sets on one row of one array is read from that row
and nowhere else, and a missing flag is absence rather than a false one; a case the flag cannot
express needs a banner of its own or a documented gap.

## 2026-10-24 — `config.set yolo` with any `scope` rewrites the profile's mode

**Evidence.** Hermes v0.22.4 (the pinned commit), `gateway/session_tui_config.py:175`: `config_set`
sends `key == 'yolo' and 'scope' in params` to `_set_command_setting` (line 312), where
`scope: "global"` flips the profile's `approvals.mode` between `off` and `manual`.

**Mechanism.** The `scope` form is Hermes's own "zap" for the whole profile. A profile at `smart`
comes back as `manual`. Without `scope` the same key changes only the session's bypass.

**Generalizable rule.** Never send `scope` with `yolo`; send `{session_id, key: "yolo", value}` only.

## 2026-10-24 — A snapshot's `yolo` is false after a gateway restart while the bypass is on

**Evidence.** Hermes v0.22.4, `gateway/session_local.py:446-461`: `_classic_cli_fields`, which
fills the snapshot's and `session.info`'s `yolo`, reads only the launch policy and the in-memory
flag. `gateway/session_busy_controls.py:150-153`, the `config.get yolo` path, re-arms the flag and
ORs in the stored copy ("After a restart only the persisted copy is set until the next turn
re-arms it: still ON").

**Mechanism.** The stored bypass survives a restart, but the in-memory flag is set again only by
the next turn, so a resumed session can report `yolo: false` while its next command runs without
asking.

**Generalizable rule.** Read the bypass with `config.get yolo`; never from a snapshot or an event.

## 2026-10-24 — Hermes resolves a `/cd` path in the gateway's folder

**Evidence.** Hermes v0.22.4, `gateway/session_mutation_policy.py:47`: `prepare_workspace`
resolves the `session.mutate` workspace path with `os.path.abspath(os.path.expanduser(...))` in the
gateway process, then refuses a path that is not a folder with `invalid_params` (line 48).

**Mechanism.** A relative path or `~` resolves against the gateway process's working folder and
home, not the session's, so `/cd ../api` would land somewhere the developer did not mean.

**Generalizable rule.** Resolve `~` and relative paths against the session's folder in Talaria and
send Hermes only absolute, normalised paths.
## 2026-10-25 — An edit or a move re-admits the prompt at the back of the queue

**Evidence.** Hermes v0.22.4 (the pinned commit), `gateway/session_queued_controls.py:209-240`:
`replace_queued` cancels the queued admission and admits the new text "at the FIFO tail under a
new identity, in one write", then settles the old row with `_settle_cancelled`. The module states
"There is no reorder verb: one FIFO per session" (lines 1 to 4).

**Mechanism.** Every edit gets a new admission id at the back, and the retired row draws a
settlement `message.complete`. Keeping an edited prompt in its place, or moving one, therefore
takes a plan of further replaces that re-admit the rows behind it in order.

**Generalizable rule.** Treat `prompt.replace_queued` as "retire and append"; restore order with a
minimal re-admission plan, never by assuming the new admission keeps the old place.

## 2026-10-25 — The contract's `session.info` type lacks the queue fields, and settlements end no turn

**Evidence.** Hermes v0.22.4: the contract types the `session.info` notification as
`SessionLiveInfo` (`apps/shared/src/gateway-contract.openrpc.json`, schema at line 37349), which
has no `pending`, `authority_epoch`, `desktop_protocol`, `execution_generation` or `revision` and
defaults `running` to `false`. The queue fanout publishes exactly those fields
(`gateway/session_authority.py:405-420`, `_publish_pending`). `_settle_cancelled` (lines 777 to
798) publishes a `message.complete` with an envelope of only `{authority_epoch, admission_id}` and a
payload `{text: "", content: "", admission_id, outcome}` for every cancel, steer and replace.

**Mechanism.** Decoding a queue fanout through the generated type drops the queue and reports the
running turn as stopped. A settlement frame looks like the end of a turn unless it is told apart by
its missing `execution_generation`.

**Generalizable rule.** Decode the queue fanout from the raw payload with every field optional, and
classify a `message.complete` with no envelope `execution_generation` as a settlement, not a turn end.
## 2026-10-24 — `session.automation` switches the goal judge off, and a new loop fires at once

**Evidence.** Hermes v0.22.4 (the pinned commit): `gateway/session_viewer_automation.py:152`
records the calling connection in `authority.viewer_automation` on every accepted
`session.automation` call, and `gateway/run_goals.py:356-357` returns from the post-turn goal
and loop hooks for such a session ("the classic CLI viewer judges and continues through
`session.automation`"). `hermes_cli/loops.py:466` stores `next_due_at=now` for a new loop, and
the gateway's `_loop_wakeup_watcher` (`gateway/run_goals.py:512`) scans every 15 seconds, firing
a due loop of an idle session unless `goal_blocks_loop_tick` holds it for an active, unparked goal
(`run_goals.py:467`).

**Mechanism.** `session.automation` is how the classic CLI drives goals from its own process: the
gateway assumes that caller now judges and continues the goal. A terminal client that only wants
to show the goal must stay off that verb, or the goal silently stops continuing while the client
stays subscribed. A loop's interval is the gap between runs, not the delay before the first, so
`/loop 45m <prompt>` starts a model turn within about 20 seconds of the session going idle.

**Generalizable rule.** Before calling a Hermes verb to read state, check whether accepting it
also claims a role; read through `session.control.read` and `config.get` instead, and treat a new
loop as already due.

## 2026-10-25 — Text typed through Herdr arrives as a paste burst in Talaria's composer

**Evidence.** `tools/smoke/src/steps2a.rs`, `typed`; `crates/talaria-tui/src/composer/paste_burst.rs`
(`BURST_CHAR_INTERVAL` 8 ms, `ENTER_SUPPRESS_WINDOW` 120 ms) and `crates/talaria-cli/src/run.rs`
(a typed draft edit is reported only while no burst is collecting). On the first live run of the
phase 2a suite, `herdr pane send-text <pane> /vers` followed at once by `send-keys enter` left
`/vers` and an empty second line in the composer and printed nothing; a 300 ms pause before Enter
ran `/version`. `Summarize @calc` sent the same way never opened the `@` list; sending
`Summarize @cal`, pausing 300 ms and then sending `c` opened it with `calc.py` selected.

**Mechanism.** Herdr writes the text's characters a few milliseconds apart, so Talaria's burst
detector takes them for an unbracketed paste: an Enter within 120 ms of the burst is a line break,
and a pasted draft opens no completion. The slash palette still opens, because it follows the
draft's first character, not the typing.

**Generalizable rule.** When a harness types into a TUI that detects paste bursts, wait past the
burst window before a submit key, and do not expect typed-only behaviour (completion lists) from
text the harness sends in one call.

## 2026-10-25 — Recorded screens show what hand-built ones leave out

**Evidence.** `tools/smoke/tests/fixtures/screens/phase2a/` and its README; `herdr pane get` and
the screens recorded from `main` at `d4deb0ed`. The hand-built screens of the red run differed
from the real binary in ways the steps depend on: system lines (`/version` output, the `/theme`
report, usage lines) carry a `· ` gutter; the palette shows an eight-row window (so `/skin` and
`/theme` fall below the Talaria group's first window) with tags at the right edge, and `/version`
is tagged `hermes`; the Ctrl+R box is a framed list with a `›` query row and `▸` match rows;
`herdr pane get` answers JSON with `result.pane.agent` (`talaria`) and `agent_status` (`idle`,
`working`); a failed shell cell's output row reads `⎿  ls: cannot access '…': No such file or
directory`; the `@` list's selected row starts with `›`; and a failed side answer (provoked with a
model the provider does not have) carries Hermes's whole provider error after `The side question
failed:`.

**Mechanism.** A screen written from an issue's quoted fragments keeps the fragments and invents
the rest, and the rest is where layout, gutters and windows live. The steps' normalisation now
drops the gutter like box-drawing characters, and the fixtures are recordings.

**Generalizable rule.** Record a fixture screen from the binary before writing the step that reads
it; a fragment-built screen proves only that the helper finds the fragment.

## 2026-10-25 — Hermes cuts a long tool subject, so a deep temporary folder hides the file name

**Evidence.** Hermes v0.22.4 `agent/display.py` (`_tail_trunc`, cutting with `...`) and
`crates/talaria-core/src/session/tool_view.rs` (`subject_of` uses the cell's Hermes context for
`patch`). A live tool-edit step showed `⏺ Edit <tmp>/talaria-smoke-8a1qfc...  ✓ +1 -1` (`<tmp>` being the macOS temporary folder):
the model passed the absolute path, and Hermes cut it before `notes.txt`. With `TMPDIR` set to the
root-level temporary folder the cell read `⏺ Edit ./notes.txt  ✓ +1 -1`.

**Mechanism.** The macOS temporary folder adds about 50 characters before the scratch project,
and the preview limit falls inside the scratch folder's name. The step now fails with "the edit
cell does not name notes.txt" in that case rather than claiming the model used no editing tool.

**Generalizable rule.** When a live check reads a path out of a tool cell, keep the working folder
short and tell "the tool ran" apart from "the cell names the file".

## 2026-10-25 — A new Herdr tab does not inherit the caller's environment

**Evidence.** A probe tab created with `herdr tab create` from a process that had `HERMES_HOME`
set printed `PROBE-NOT-SET` for `[ -n "$HERMES_HOME" ]`; the phase 1 evidence of #211 records
the same workaround. The `fixture` profile of the test gateway lives only in a separate Hermes
home, so a Talaria started in a smoke tab cannot find it on its own.

**Mechanism.** The shell of a new pane starts from the Herdr server's environment. The live runs
pass `--talaria` a two-line launcher that sets `HERMES_HOME` and runs the binary as a child, so the
foreground check still finds the launcher's path.

**Generalizable rule.** Anything a pane-driven test needs from the caller's environment must ride
on the launch line or in a launcher; the tab will not carry it.

## 2026-10-25 — Herdr reports a finished turn as `done`, not `idle`

**Evidence.** `tools/smoke/src/screen2a.rs`, `agent_state`. Two live phase 2a runs skipped
`pane-state` with "herdr pane get shows no agent state". A probe pane on Herdr 0.9.4 reported
`agent_status` `idle` after startup, then `working`, `working`, `done` across one prompt, and `done`
3 s later.

**Mechanism.** Herdr splits the ready state by whether anyone has looked at the pane since the
turn ended: `idle` when seen, `done` when not. The smoke panes are never focused, so after the
first turn they stay `done`, and a check that waits for `idle` never sees it.

**Generalizable rule.** Treat Herdr's `done` as ready, the same as `idle`; only `working` and
`blocked` mean the agent is busy.

## 2026-10-25 — A harness's tmux session draws the user's tmux settings

**Evidence.** `tools/smoke/src/steps2a.rs`, the tmux-pane step's `new-session` line. A live run's
failure screen of the tmux pane held a `── <host> ──` line although the session's status line was
off: the user's tmux configuration sets `pane-border-status top` with the pane title, which
defaults to the host name. In the same run the pane was about 39 columns wide, and Talaria wrapped
the edited draft `[Pasted text #2 +120 lines] plus-two` onto two composer rows.

**Mechanism.** A new session on the user's tmux server takes the global options of the user's
configuration. `set-option` without `-g` changes only the new session's window, so the run turns
both lines off there and leaves the user's own sessions alone. The paste-editor step now joins the
composer's rows before it looks for the edited draft.

**Generalizable rule.** A harness that opens a multiplexer session must switch off every chrome
line that can show the host, and must read a draft across the composer's wrapped rows.

## 2026-10-25 — First live runs of the phase 2a smoke suite

**Evidence.** `cargo test -p smoke --test live_smoke2a -- --ignored --nocapture` with `TMPDIR` set
to the root-level temporary folder and the launcher above, against the pinned gateway, profile
`fixture`, `minimax-m3.1-flash` on `ollama-cloud`, Herdr 0.9.4, tmux 3.7c, on 2026-10-25. On
`main` at `d4deb0ed` the runs stopped at `palette`. Two Talaria fixes (the order of the Talaria
commands, and the paste routing of a line that starts with `/`) went first into a private build,
where the sixth run passed in 146 s, and then onto `main` with #324; the first run on `main` at
`f316c6f1` passed in 157 s. The fifth private run printed these step times before the model
wandered in `paste-editor`: `startup` 5.8 s, `plain-answer` 5.6 s, `tool-shell` 11.3 s,
`tool-edit` 8.9 s, `palette` 2.8 s, `mention` 6.4 s, `shell` 1.1 s, `btw` 1.4 s, `pager` 1.7 s,
`history-search` 0.4 s, `editor` 2.8 s, `theme` 0.1 s, `pane-state` 8.9 s, `checklist` 58.5 s,
`quit` 0.3 s, `resume` 11.0 s, `tmux-pane` 5.5 s, `paste-collapse` 5.3 s, `file-drop` 12.6 s; the
third private run had `paste-editor` 4.8 s and `tmux-quit` 0.6 s. Two runs failed on the model, not on
Talaria: once it answered `harbor` for the token `harbor-<n>`, and once it searched the project for
"the expected reply" past the 60 s limit.

**Mechanism.** The step limits of spec section 9.6 were estimates; apart from `checklist`, whose
plan includes a sleep, each measured step took a small part of its limit. The tmux steps ask the
model to copy a token out of a paste or a file, and a fast model sometimes shortens or explores
instead, so a single run can fail on wording the spec fixes.

**Generalizable rule.** A live suite's first runs are a survey: measure each step, treat every
stop as a finding for its owner, never as a limit to relax, and tell a model's miss apart from the
client's screen before calling a run red.

## 2026-10-26 — Live inbound events must refresh context visibility

**Evidence.** The `context_wiring` regression sends both `session.usage` and
`message.complete` through the application's live inbound handler after committed
compaction. Each event clears the hidden-context flag and supplies a fresh context
percentage to the status view.

**Mechanism.** The live handler applies inbound frames directly rather than using
the local event reducer. Observing context only in that reducer left the tracker
stale after compaction, even when the session reducer received fresh usage. The
live handler now observes the accepted event alongside its session fences.

**Generalizable rule.** Test state observers through the production ingress path,
including the view inputs they control.

## 2026-10-26 — process.list on the shared owner is not the legacy projection

**Evidence.** At the pinned Hermes release, `gateway/session_ancillary.py::process_snapshot`
returns `started_epoch` and `output_tail`, without `uptime_seconds` or `output_preview`.
**Mechanism.** The shared session owner exposes its registry snapshot rather than the legacy
terminal projection. Talaria computes elapsed time from the supplied wall clock and merges the tail.
**Rule.** Read the handler serving the actual connection before consuming a legacy method's fields.

## 2026-10-26 — The process tool is process_manage, not process

**Evidence.** The pinned tool registry names process control `process_manage`; Desktop's older
refresh trigger watches `process`. **Mechanism.** A correct RPC implementation can still leave a
stale list if its tool-completion trigger watches the wrong name. **Rule.** Refresh after `terminal`,
`process_manage`, and the compatible older `process` name.

## 2026-10-26 — Output chunks share the replay ring

**Evidence.** The pinned shared event publisher gives `agent.terminal.output` the session's sequence
and replay epoch. **Mechanism.** Output occupies the same bounded replay history as conversation
events, so chatty processes shorten the reconnect window. **Rule.** Bound local output and reconcile
polled snapshots; never assume every chunk survives a disconnect.

## 2026-10-26 — An open kill reply can carry an undeclared scope warning

**Evidence.** The pinned registry returns a systemd unit string in `scope_stop_failed`, while the
generated kill result discards that undeclared field. The service regression supplies the real
string shape and requires the child-process warning. **Mechanism.** This call retains the raw
reply beside its generated decoding; the typed helper alone cannot recover a discarded field.
**Rule.** Preserve required open-result evidence before decoding, without changing the generated
contract or treating the warning string as a boolean field.

## 2026-10-26 — Terminal output chunks reach the attached client

**Evidence.** The live background-process test on pinned Hermes v0.22.4 observed
`agent.terminal.output` during its ten-second read and printed `TERMINAL_OUTPUT_EVENTS: seen`.
The recorded background-work scenario also contains five output events before the kill.
**Mechanism.** The local-viewer process sink publishes chunks on the attached session stream.
**Rule.** Consume chunks when available, while retaining polled tails for missed or absent events.

## 2026-10-26 — A detached approval can finish with an awaiting-approval answer

**Evidence.** The live dangerous-command probe received `background.complete` saying the recursive
delete was awaiting approval and had not run; its probe folder survived. No approval request reached
that test connection before completion. **Mechanism.** A side agent can return a pending-approval
tool result as its answer instead of exposing an answerable card on the parent stream.
**Rule.** Report the observed background answer and preserve the normal approval path; never retry
the command with an approval-bypassing option.

## 2026-10-26 — Background completions need a scope, not a switch

**Evidence.** At Hermes v0.22.4 a scheduled run is a session with `source='cron'`, and the live
listing skips only the internal sources (`kanban`, `tool`, `oneshot`), so scheduled runs and other
clients' sessions appear in the fleet and finish all day. Hermes Desktop's own notification
settings say the same in a comment: the completion kinds fire only for the active session, "so a
busy gateway (messaging, kanban, cron) can't spam a toast per background session". Talaria's
default follows: `[notifications] fleet_finished` is `watched`, so a background turn that finishes
alerts only when this Talaria has touched that session
(`crates/talaria-core/src/fleet_attention.rs`, the `finished` scope and the watched set).

**Mechanism.** A switch cannot be right for both kinds of session: the one the operator
dispatched and the one a cron job started. The scope separates them by what the operator did,
not by what the session is, and it needs no new state from the fleet, because the tracker
already knows which rows it has seen foreground or subscribed.

**Generalizable rule.** Alert on a background event by default only for the sessions the user
touched, make anything wider an explicit opt-in, and keep the counter that shows what the
narrower rule skipped.

## 2026-10-26 — Live terminal evidence has a source and a lifetime

**Evidence.** The [approved live-acceptance corrections](https://github.com/infiquetra/talaria/issues/248#issuecomment-6430930652)
and preserved reruns showed that an open fleet overlay hides transcript notices, completed child
rows can disappear when the parent's next message starts, and background startup notices share
text with result footers. A focused approval card also consumes typed quit input, while an extra
Escape after an overlay closes can interrupt the foreground turn; review checks via /changes and v
and attach checks where Hermes resolves local- plus 16 hex itself likewise depend on reading the
active surface after each transition settles.

**Mechanism.** Rendered overlays, transient rows, and committed native scrollback expose different
states at different times. Capturing a fast transition too late loses the evidence; counting a
shared substring counts both the startup notice and the result. Input routing likewise follows
the current focus rather than the tester's intended destination.

**Generalizable rule.** Choose the read source, capture time, and input sequence from the state
being proved; match the specific result marker and disclose harness setup mistakes separately.

## 2026-10-26 — A displayed identity cannot authorize a later restart

**Evidence.** The doctor's report shortens instance ids to eight characters, while
`DoctorFacts`, `ask_input` and the restart state retain the full instance id. The service
compares that full value with a fresh `identify` response before it can send the request.
**Mechanism.** A display prefix is suitable for a person reading a status row, but cannot
distinguish every instance or protect a confirmation that stayed open during a replacement.
**Rule.** Build a consequential action from retained typed facts and recheck its full identity;
never reconstruct its authority from rendered text.

## 2026-10-27 — Redact complete secrets before cutting display text

**Evidence.** The doctor's scrub regressions cover the 39/40-character token boundary,
a token crossing the display limit, and a shell-quoted path outside the known home.
**Mechanism.** Cutting first can retain part of a credential; overlooking backtick quotes can
leave a path untouched. **Rule.** Redact complete token runs before truncation, and treat quote
wrappers as path boundaries while retaining the quotes themselves.
## 2026-10-26 — Readiness and key validation answer different questions

**Evidence.** At the pinned Hermes revision, `hermes_cli/inventory.py::_apply_picker_hints`
marks catalogue placeholders unauthenticated; `tui_gateway/methods_complete.py` forces a
successful `model.save_key` result authenticated, including a synthetic row with no models.
Provider reducer tests cover that empty-model result, rejected validation, and replies that
arrive after a key card closes. The configuration-surface probe for #249 reached
`model.save_key` and `model.disconnect` through the legacy socket fallback: unknown-provider
calls returned 4002 and 4005. That establishes route reachability, not a successful key write.
The real-key operator save remains a separate acceptance
step; this implementation run did not save a real credential or establish that an already
running session adopts one.

**Mechanism.** Catalogue readiness describes saved configuration, whereas validation makes a
separate provider request. The key value stays in a zeroizing terminal field; domain effects
name a variable or provider and hand execution one owned zeroizing copy. Discarded checks
cannot authorize a replacement card. A close captures existing sign-in sessions synchronously
before asynchronous cancellation, so reopening does not let an old close cancel a new flow.

**Rule.** Separate configuration readiness from live credential validation, and bind every
asynchronous answer or cancellation to the state that created it.

## 2026-10-27 — Capture loaded rows before judging a screen

**Evidence.** The combined settings, providers, model roles, profiles and doctor smoke run
passed all 17 steps in 59 seconds; the ignored live test independently passed in 59 seconds.
The first complete passing run measured, in seconds: startup 4.6; plain-answer 5.2;
config-browse 3.9; config-invalid-input 4.4; config-secret-refused 3.7; providers-tabs 1.6;
providers-key-masked 3.3; models-page 2.8; models-bad-preset 5.7; profiles-list 2.3;
profiles-bad-names 4.4; doctor-overlay 2.3; quit 0.4; resume 11.4; profiles-cli 1.4;
doctor-cli 1.7; no-gateway 0.5. Every measured step stayed within its existing budget.
Earlier development runs exposed premature reads and differences from the synthetic screens.
The real recordings confirm masked paste without Enter and preset-list focus after Left.

**Mechanism.** Overlay titles precede loaded rows, provider tabs load independently, and
profile details can disappear after cancellation while every list row remains unchanged.
The key card's static destination hint starts with “Saved to profile”; it describes where
a future save goes. The smoke guard exempts that line and still rejects a separate save
or restart result on every read. Fixtures retain the captured content with private values,
blank padding and empty borders removed; fault injection checks that its target still exists.

**Generalizable rule.** Wait for the data being checked, compare the complete relevant list,
and distinguish a static explanation from a completed action without relaxing result guards.

## 2026-10-27 — MCP catalogue transport text is not a transport kind

**Evidence.** At the pinned Hermes release, `tui_gateway/methods_tools.py` stringifies a catalogue
`TransportSpec` and reads an absent `env_keys` attribute as an empty requirement list. Its socket
install builds the server configuration without collecting missing credentials.
**Mechanism.** The dataclass text includes a URL and static environment configuration, while the
catalogue row needs only the `http` or `stdio` discriminator. A successful install does not prove
the server can authenticate.
**Rule.** Normalize only the transport discriminator, never display the dataclass text, and offer
the terminal install command after an installed server's first failed test or sign-in.

## 2026-10-27 — MCP reload has a stricter parameter allowlist

**Evidence.** Pinned `gateway/session_ancillary.py` accepts only `session_id`, `confirm`, `rev`
and `profile`. The generated request always serializes `always: false`; the exact-object test
for the typed override requires its absence.
**Mechanism.** Default-valued generated fields can still violate an independently validated
handler's allowlist. The first request returns a confirmation warning without reloading anything.
**Rule.** Use the typed omission override and send confirmation only after the user accepts the
warning. Refreshing a list must never reload servers.

## 2026-10-27 — Overlay preparation must preserve command intent and poll deadlines

**Evidence.** MCP application integration prepares its profile-bound web client asynchronously.
An initial apply command therefore reaches the reducer before that service is ready. Sign-in
polls also have absolute due times while keys continue to arrive.
**Mechanism.** A refresh cannot reconstruct the earlier apply intent; deadlines based on the last
input can keep moving into the future during typing.
**Rule.** Retain an operation's intent until preparation finishes, clear it on close, and anchor
poll and repaint deadlines to the operation rather than the latest input.
## 2026-10-27 — Memory saves can store values before refusing activation

**Evidence.** At Hermes commit `4d04303818b61bf3aa09278af48356315515965b`,
`hermes_cli/web_routers/memory_providers.py` saves plain provider fields before calling the
readiness check. The memory service mock reproduces a refusal after field persistence; the
state tests check each returned field and the active provider separately.

**Mechanism.** Readiness and persistence are separate steps, so a refusal does not establish
that a submitted value remained unchanged. Secret presence also cannot establish that a new
secret replaced an existing one.

**Rule.** Read state back after a mutation that might have reached the route, and describe only
the evidence the response supplies.

## 2026-10-27 — Paused clocks and real loopback sockets need coordination

**Evidence.** The memory deadline test initially timed out on a 44-second mock reply despite a
45-second request deadline. A bounded mock clock driver passed the same deadline check twenty
times consecutively without changing assertions or production deadlines.

**Mechanism.** Tokio can advance a paused clock to the next timeout while the kernel is still
making loopback traffic readable. The mock keeps the runtime polling socket readiness and
advances its configured server delay explicitly. Its driver stops after 200 iterations so a
request that never reaches the server cannot keep the test running forever.

**Rule.** Coordinate paused time with real socket readiness in test support, and bound the driver
instead of changing production timeouts to accommodate a test runtime.

## 2026-10-27 — Scheduled job requests need a named profile

**Evidence.** At pinned Hermes v0.22.4 (commit `4d04303818b61bf3aa09278af48356315515965b`),
`hermes_cli/dashboard_auth/native_http.py` rejects `/api/cron/jobs` requests without a profile
query and checks the supplied profile against the ticket. The same guard does not require that
query for `/api/cron/delivery-targets`.

**Mechanism.** Job discovery can otherwise scan across profiles, while a native HTTP ticket
grants access to one profile. **Rule.** Name the ticket's connected profile on every scheduled-job
route and leave the delivery-target route scoped by the ticket.

## 2026-10-27 — A connector read can create an identity

**Evidence.** At Hermes commit `4d04303818b61bf3aa09278af48356315515965b`, account connector
methods call `ensure_guest_identity()` before performing their work. Merely loading connector
accounts therefore differs from a passive messaging-platform read.

**Mechanism.** A screen-local consent flag can be lost on reconnect or bypassed by a second
caller. The app owns one shared, profile-keyed consent registry, and the service checks it
immediately before every connector socket call.

**Rule.** Gate calls by their actual side effects, share consent across callers, and enforce the
gate again at the service boundary.

## 2026-10-27 — A successful save must not erase a newer draft

**Evidence.** The connector reducer's regression tests keep a newer secret draft, including an
editor still open, when an earlier save succeeds. The local editor tests also preserve the
accepted value for retries while a replacement is being typed.

**Mechanism.** A write result describes the values submitted with that write. Clearing the
whole draft store after it returns can erase edits made while the request was in flight.

**Rule.** Track submitted draft versions, clear only the confirmed versions, and separate editor
buffers from accepted drafts and retry values.

## 2026-10-27 — Configuration proposals need the same boundaries as handwritten edits

**Evidence.** Offline configure tests exercise split credential-shaped text, hidden-session tool inventories, per-key readbacks, and saved cron jobs whose scheduler registration failed. A mock confirmation scenario originally supplied a fresh main model different from its baseline, which correctly triggered the conflict guard before a confirmation could occur.

**Mechanism.** A model proposal is untrusted input, not permission to write. Detect secrets before shortening strings or recording history, keep withholding markers tainted across validation passes, and apply only through the service that owns the mutation. Compare fresh state with the proposal baseline before writing; confirm success from a separate readback. A saved job is already durable even when its scheduling step fails.

**Generalizable rule.** Preserve authorization and freshness checks across adapters, and repair a contradictory test setup instead of bypassing the guard it needs to exercise.

## 2026-10-27 — A masked field check must inspect every displayed column

**Evidence.** The Phase 4b smoke suite's Signal-card check originally read only the state
column. A row such as `SIGNAL_HTTP_URL  set  unexpected` would therefore have passed the
masking check. `tools/smoke/src/screen4b.rs` now classifies trailing columns as stored text,
and its unit test covers both `set` and `not set`. These are synthetic offline checks;
no live account or gateway mutation was performed.

**Mechanism.** Column splitting separates a valid state label from an invalid exposed value.
Accepting the state label alone ignores the part of the row the check exists to protect.

**Generalizable rule.** A secrecy check consumes the complete displayed field, including
trailing columns, before accepting a masked state.

## 2026-10-27 — Screen checks wait for loaded data and isolate shell output

**Evidence.** The combined capabilities and integrations smoke suite passed all 14 steps
in 58 seconds against the isolated test gateway. Step times in seconds: startup 3.0;
plain-answer 5.8; mcp-browse 2.4; capabilities-browse 2.5; memory-open 1.4;
memory-commands 21.6; cron-browse 1.3; messaging-browse 2.9; connectors-consent 1.3;
configure-secret-refused 4.0; quit 0.8; resume 9.6; capabilities-cli 1.2; no-gateway 0.4.
All steps stayed within their existing limits and the 900-second default deadline.
Recorded controls cover the real title-and-tab row, composer borders, platform rows,
masked Signal field, consent footer and secret refusal. The pinned synthetic controls
remain unchanged. No consent, credential, installation or configuration write was confirmed.

**Mechanism.** A tab can show its title before its rows arrive. Real platform and field rows
use punctuation rather than synthetic table columns. A command diagnostic may have no
terminating newline, and a shell prompt can arrive in the same capture as its completion
marker. Save the actual exit status, print it on a separate line, and stop the command's
capture at its own marker so a shell prompt cannot count as a file in an empty directory.
Only terminal borders are removed when checking an empty composer; draft characters stay.

**Generalizable rule.** Wait within the original deadline, preserve complete secrecy and
idle predicates, and delimit each command's output before interpreting its rows.

## 2026-10-27 — Live smoke receipts distinguish key dispatches from observed closure

**Evidence.** On candidate `6014d65`, the two phase 4b acceptance smoke runs passed all
14 steps in 55 s and 54 s, with exit 0, no remaining smoke tab or tmux session,
`cmp=0` and `croncmp=0`. Step times in seconds, first/second: startup 2.8/2.8;
plain-answer 5.6/5.6; mcp-browse 2.0/2.0; capabilities-browse 2.0/2.0;
memory-open 1.1/1.1; memory-commands 21.3/21.3; cron-browse 1.1/1.1;
messaging-browse 2.4/2.4; connectors-consent 1.1/1.1;
configure-secret-refused 3.6/3.6; quit 0.7/0.7; resume 9.4/9.1;
capabilities-cli 1.2/1.2; no-gateway 0.6/0.6.

**Mechanism.** All eight screen steps use visible reads (`vis`), including the inline memory
commands; none needs recent-history reads (`rec`). Reads wait while profile data is loading.
The source dispatches two Esc presses during MCP navigation, and one each before teardown
for capabilities, memory and cron. If an overlay title or consent remains, teardown can
send up to three additional Esc presses; messaging and connector consent use that
conditional teardown directly. Successful steps require the overlay to close and the idle
composer to return; MCP compares normalized before/after reads, and memory's first-Esc
predicate requires it to close on that first press. The harness did not instrument actual
conditional loop iterations, so these receipts cannot supply runtime key counts.

The initial and subsequent visible reads reject all 15 ordinary-text write notices:
`Saved.`, `Saved the key`, `MCP servers reloaded.`, `Installed `, `Removed `, `Deleted `,
`Cron job '`, `Curator paused`, `Curator resumed`, `Curator running`, `Configured profile`,
`Pairing approved`, `Renamed to`, `Signed in to` and `Applying `. Neither passing run
triggered a banner failure. Protected-file byte comparisons and separate cron-ID comparisons
support the recorded read-only behavior; no installation, consent or credential save was approved.

**Generalizable rule.** Record timings and read sources, distinguish source-defined key
bounds from observed closure, and check ordinary write notices alongside configuration bytes
and separately stored job IDs.

## 2026-10-27 — Operator restoration needs both file controls and owner read-backs

**Evidence.** The operator confirmed all 30 remaining rows on candidate `6014d65`
in [the acceptance comment](https://github.com/infiquetra/talaria/issues/262#issuecomment-6458572665).
The provider key, MCP server, main model and cron job were configured inside Talaria;
the two shell-history audits returned 0. The first key save changed the protected-file
snapshot (`cmp=1`), and final restoration returned `cmp=0` and `croncmp=0`.
Read-backs showed no OpenRouter key, no MCP servers, the original main model and no cron jobs.
All seven opted-in live write commands passed against Hermes v0.22.4 with no skipped test.

**Mechanism.** The user-memory file is `memories/USER.md` under the profile home, so the
top-level snapshot does not cover its deletion. The operator backed up that file, observed
only USER.md become empty, restored the original state and compared it separately (`cmp=0`).
Cron jobs also live outside the top-level snapshot; their IDs need the separate `cronids`
comparison. OAuth used a browser and, over SSH, a pasted callback. Outside the five-row
in-app check, cleanup used the Hermes skill-uninstall command, removed temporary key-file
entries and restored the memory backup. Those operations are explicit parts of the receipt,
not evidence that every task can be completed inside Talaria. The operator reported no
remaining byte differences in the protected baseline or restored memory file; the individual
model, toolset, curator, connector and messaging read-backs establish their restored values.

**Generalizable rule.** Prove that a snapshot detects a write, then combine scoped file and job-ID comparisons with each owner's restored-value read-back.

## 2026-10-27 — Concurrency probes must separate attachment from durable results

**Evidence.** At the pinned Hermes v0.22.4 source, gateway/session_controls.py's
create handler resolves a supplied title under the authority's titled-create lock
before staging a session. Its receipt handler reads the admission ledger and saved
result without invoking attach; its submission guard requires a subscription on
that connection. The live concurrency harness consequently omits title, counts
unique session ids before submitting, and exercises receipt collection separately
from resume and a new submit. These are source readings; the implementation seat
has not run the live gateway measurements.

**Mechanism.** A shared title silently collapses parallel creates into one session.
A durable receipt can survive a disconnected client while that client's right to
submit still requires a fresh attachment. Treating a receipt as reattachment makes
recovery appear successful until the next prompt is refused.

**Generalizable rule.** Prove distinct sessions before measuring concurrency, and
verify result recovery and permission to submit as separate operations.

## 2026-10-27 — Recompute health before selecting concurrency defaults

**Evidence.** The independent gateway concurrency health test changes a record's
turn-failure count without editing its cached healthy flag. Selecting widths from
that flag preserves an invalid width; recomputing the seven criteria from the
measurements returns the last contiguous healthy width. The layout-switch test
also verifies the selected topology, capped default, memory cost and cited records.

**Mechanism.** Cached verdicts can lag measurements when a result is imported or
revised. Both the width selection and its recommendation must use the same health
calculation against the width-one baseline.

**Generalizable rule.** Derive a measurement-based recommendation from the recorded
measurements and baseline each time it is computed.

## 2026-10-28 — Healthy width depends on the entire measured prefix

**Evidence.** The live gateway measurement found per-session width 5 healthy, while its
width-1 control exceeded the foreground maximum; shared width 1 was healthy but width 5
exceeded foreground p95. All A turns completed. D recovered ten saved results after a
connection drop, and E refused a detached submit before a successful resume and next turn.

**Mechanism.** A successful isolated width does not prove the lower widths meet the same
latency and delivery criteria. A saved receipt is durable result evidence but does not grant
an attachment for a new submission.

**Generalizable rule.** Select a contiguous healthy width and verify receipt recovery and
reattachment independently.

## 2026-10-27 — Parse TOML manifests as documents

**Evidence.** With `toml` 1.1.8, parsing a complete Cargo manifest using
`str::parse::<toml::Value>()` rejected its first table; `toml::from_str::<toml::Value>()`
accepted the same manifest, and the dependency boundary test then caught a deliberately
added terminal dependency.

**Generalizable rule.** Use `toml::from_str` for complete TOML documents and reserve a
value parser for standalone values.

## 2026-10-27 — Drain JavaScript between individual workflow outcomes

**Evidence.** The workflow replay reproduction prepares two pipeline items in the opposite
order, then issues identical choice calls with different occurrence results. Delivering one
outcome and draining QuickJS jobs before the next preserves the original result assignment;
the replay test reuses all six outcomes with zero backend requests. The concurrency test
still reaches five in-flight calls and finishes at 500 ms of paused Tokio time.

**Mechanism.** Host functions enqueue owned commands and create JavaScript promises. The
runner alone admits calls, polls backend futures in invocation order, and settles one promise
per turn. The runtime's interrupt flag must also be checked when initial evaluation returns
an exception: a synchronous loop can interrupt before the controller is returned. QuickJS
0.14 reports stack exhaustion as `Maximum call stack size exceeded`; the engine normalizes
that to include `stack overflow` while retaining the original message.

**Generalizable rule.** Make completion delivery an explicit loop step, and inspect stopping
flags on every path out of the JavaScript runtime, including initial evaluation.

## 2026-10-27 — QuickJS resource exceptions differ from interrupts

**Evidence.** The bundled QuickJS source in `rquickjs-sys` 0.14.0 implements
`JS_ThrowOutOfMemory` with an ordinary internal error and `JS_ThrowStackOverflow` with an
ordinary range error. A dry-run probe wrapping recursive overflow in `try/catch` completes
with `["caught","RangeError","Maximum call stack size exceeded"]`. The 43-test suite covers
uncaught exhaustion and passes, but does not cover this distinction. The safe `rquickjs` API
offers an uncatchable interrupt handler, but no native resource-exception hook; the gap has
been reported for the engine integration review.

**Generalizable rule.** Probe whether resource limits can be caught before promising that
native exhaustion always ends a run, even when uncaught-exhaustion tests pass.

## 2026-10-27 — Generate valid time-ordered run IDs in property tests

**Evidence.** A run ID encodes 128 bits (48 for time and 80 random bits) in 26
base32 characters, which have room for 130 bits. Consequently its first character
can encode only values 0 through 7; choosing from the full alphabet there can
produce a value outside the run ID's range.

**Generalizable rule.** When generating valid run IDs for property tests, draw
only 0 through 7 for the first character and the full alphabet for the rest.

## 2026-10-29 — P6-04 composer modes keep the existing input boundaries

**Evidence.** The default composer map in `crates/talaria-tui/src/keys.rs` already
assigns both Ctrl+V and Alt+V to clipboard images. The live screen in
`crates/talaria-cli/src/run.rs` owns the composer and routes history search before
composer input. The Vim command and rendering checks exercise grapheme carets,
the shared kill buffer, and mode-specific handling.

**Rule.** Give an optional composer mode no default toggle chord; claim the
configured history-search chord only while the Vim composer has focus. Keep the
Vim command set bounded: macros, named registers, ex commands, search, text
objects, marks, and insert-mode remaps stay outside this subset.

The existing configuration document already contained 581 lines before this
change, with a default-key block exceeding 300 lines. The earlier 200-line
estimate is therefore stale; the documented defaults still load without notices.

**Rule.** Preserve the complete default map when a later configuration change
outgrows an old document-length target.

During `UAT-6` operator rehearsal (`dw` followed by `u` on `alpha beta gamma`),
`apply_operator_motion` in `crates/talaria-tui/src/composer/vim.rs:578` invoked
`self.motion(...)` before `Snapshot::of(composer)` ran in `apply_span`, so undo
restored the post-motion target caret (`11`) instead of the pre-operator caret (`6`).
Restoring `composer.draft.set_caret(start)` immediately after `self.motion(...)`
ensures the undo snapshot captures the pre-operator caret (`composer_vim.rs:486`).

**Rule.** When a motion helper mutates caret state as a side effect, restore the
pre-operator caret before recording the undo snapshot for an operator span.

### 2026-10-27 — A durable operator answer also needs a consumption barrier

A `call_resolved` append wakes backend futures before the polling task has necessarily deleted the
answer file. An immediate resume could consequently meet the poller's short-lived reference to the
old journal and report a locked run. The operator-answer tests reproduced this while exercising abort
followed immediately by resume. The journal now tracks consumption in progress and wakes resolution
waiters again after deletion; reopening and repeating a resolved RPC remains safe across crashes.

Rule: sync the answer before acting, and complete answer-file consumption before releasing its waiter.

### 2026-10-28 — Idle disk writers must let virtual clocks advance

The independent outage test waits through ten virtual minutes of healthy inference. An idle receive
loop inside a permanent `spawn_blocking` task prevents Tokio's paused clock from advancing. The writer
now receives on a dedicated thread, offloads each disk batch through `spawn_blocking`, and keeps one
blocking marker only while appends await their synced acknowledgements. This also prevents a virtual
watchdog from racing a queued disk batch. The unchanged outage and group-commit tests pass.

Rule: register pending disk work with Tokio, but keep idle channel waits out of its blocking pool.


### 2026-10-28 — A receipt read does not establish event ownership

The Hermes binding's offline receipt, replay and stop tests distinguish reading an
admission from attaching its session. A receipt can seed admission metadata for an
explicit stop, while only creation or attachment enables its event feed. Reading
an older admission must also preserve the latest admission used by stop; otherwise
a concurrent history read can target the wrong generation. The receipt-only stop,
latest-admission and replay-gap tests exercise these boundaries.

The binding integrates with the real journal's durable start barrier. Offline
backend drivers must record `AgentStarted`, or forward the engine's event channel,
before waiting for an agent result. Resume drivers release the previous journal
and record the new execution's start; they inspect the new transport's frames to
prove that recovery creates and submits nothing twice.

Rule: keep receipt metadata, subscription ownership and durable engine starts
explicit, and fence stop against the latest admission's execution generation.


### 2026-10-28 — Scope transport boundaries to the engine when adding an adapter

The production Hermes binding requires normal transport dependencies in the
workflow crate. Its earlier crate-wide transport ban rejected that adapter even
though the engine imported none of it. The boundary test now checks terminal
libraries across the whole dependency tree and retains the Hermes import ban in
the engine, mock backend and dry-run modules. Core layering tests are unchanged.

Rule: when a crate gains an adapter, keep the pure engine's import boundary
explicit and retain terminal dependency bans across the entire crate.

## 2026-10-28 — Process handoffs must preserve serialized recorder fields and ownership

**Evidence.** The runner's recording handoff test initially failed because it looked for the
Rust field `t_ms`; the recorder serializes that field as `tMs`. With the serialized spelling,
the real recorder writes a parent and child stream with one header, increasing sequences,
and nondecreasing timestamps. The child-lifecycle test also checks that startup retains a
process-id marker naming the child itself, and exit removes only that owned marker.

**Mechanism.** The child uses the existing recorder and connect hook. An append writer joins
its stream to the completed parent segment; it does not implement transport or redaction.
Final workflow counts likewise come from the synced journal `run_finished` record: the
journal's `summary()` returns a replay view rather than the persisted finish-count schema.

**Generalizable rule.** Verify process handoffs against serialized bytes and durable ownership,
not internal field names or a file's mere existence.

## 2026-10-28 — Dropping an orchestration future must also stop its engine thread

**Evidence.** The integrated runner recovery tests initially found the journal still locked
after cancelling the runner future. The engine runs on its own thread, so aborting the
application-channel relay did not cancel that thread or release its journal backend. The
runner now cancels the engine and aborts the event forwarder when its task owner drops;
resume allows a bounded interval for that release before reporting an active writer.

**Rule.** Cancellation ownership must cover worker threads and channel forwarders as well as
the future that waits for their results.

## 2026-10-28 — Reviews must carry the reviewed revision's file text

Workflow worktrees start at the operator's committed HEAD, even when a review
names a different head or follows an implementation made in another worktree.
Reading the reviewer's checkout can therefore miss newly added files and judge
stale code. The built-in collector pins the reviewed commit and supplies capped
`git show` context; reviewers and verifiers receive an explicit revision warning.
The independent other-revision and ultracode child fixtures check this handoff,
and replay tests confirm the same report without backend calls.

Rule: when a worktree's checkout differs from the revision being evaluated, carry
that revision's evidence explicitly and identify which local files are stale.
## 2026-10-28 — A skill update must remain undiscoverable until publication

**Evidence.** The pinned Hermes [command scanner](https://github.com/NousResearch/hermes-agent/blob/4d04303818b61bf3aa09278af48356315515965b/agent/skill_commands.py#L422) and [skill-index walker](https://github.com/NousResearch/hermes-agent/blob/4d04303818b61bf3aa09278af48356315515965b/agent/skill_utils.py#L22) both exclude
`.locks`; the command scanner also rescans when a profile's skill-folder signature changes.
The installer therefore stages its new and rollback copies below `skills/.locks/`, keeping
only the published target visible. The install record is saved while both target and record
locks remain held; a crash can then be resolved by comparing the published hashes with the record.

**Generalizable rule.** Put recoverable staging under an explicitly excluded scan path and
hold the writer locks until both publication and its ownership record agree.

## 2026-10-28 — Observe terminal transitions before sending more input

A successful quit marker does not prove the terminal has returned to its shell.
The workflow smoke extension checks both foreground process state and a visible
shell prompt in the resumed pane before it runs CLI checks in the first pane.
The independent resume-shell-missing case keeps an exit marker but withholds the
shell, and must fail before any CLI command. Each command also isolates newly
appended output so old successful results cannot satisfy a later check.

An Esc dismissal is sent once and observed up to three times. Retrying the key
instead can advance a later view; the independent stuck-overlay case caught this
in the first implementation without any assertion change.

Rule: retry observations before sending another dismissal key, positively observe
the shell after quitting, and judge commands only from their completed output.

## 2026-10-28 — Check new fixtures against every existing privacy scanner

A root placeholder followed by several path components passed the new workflow
fixture scan but triggered thirteen suffix matches in the older shared scan.
The fixture author replaced complete folder prefixes with opaque placeholders;
the fake reconstructs real paths only at runtime. Both scanners then passed
without changing their assertions or detection rules.

Rule: use whole-folder placeholders in public fixtures and run every existing
privacy scanner when adding a fixture family.

## 2026-10-28 — Drive smoke predicates with the integrated binary's actual screen family

The Stage 0 binary captures show that the empty run picker has an unprofiled boxed title,
while a run's progress view has the profiled title. The legacy keyboard mode offers Alt+Enter;
the active-work count is in the status line. A stopped-gateway launch uses the runner's
`gateway not found` diagnostic. Replacing the synthetic examples with scrubbed pseudo-terminal
and command captures exposed three screen-test failures before the new suite's parsers changed.
Both composer hints remain accepted, active work still blocks idle checks, and earlier suites
and their tests remain byte-identical. The loopback gateway used recorded contract frames;
these fixtures make no live-acceptance claim.

Rule: record each actual screen family before writing smoke predicates, and keep terminal
protocol variants and wrapper exit markers explicit.

## 2026-10-28 — A call recorded only as `call_intent` before a crash has not yet acquired a scheduler permit

**Evidence.** `DurableBackend::resume_unfinished` in `crates/talaria-workflow/src/journal/durable.rs` and `resumed_call_intent_respects_max_in_flight` in `crates/talaria-workflow/tests/scheduler_composed.rs`. Issue #421.

**Mechanism.** `DurableBackend::fresh` writes `Record::CallIntent` before awaiting `gate.acquire(..., GateReason::Fresh)` so a crash while queued still leaves an auditable call intent in `journal.jsonl`. When a runner crashes while calls are waiting at the gate, those calls have `CallHistory { intent: Some(...), last: Record::CallIntent }` and no `TurnDispatched` record. Resuming them with `GateReason::Reattach` bypassed `max_in_flight` because `Reattach` is reserved for turns already running on the gateway. Yielding once on resumed executions before new calls write `CallIntent` and acquiring `GateReason::Fresh` for `Record::CallIntent` entries restores the configured concurrency bound.

**Generalizable rule.** Reserve `GateReason::Reattach` for work already running on the remote authority; a crash before `TurnDispatched` must re-enter the scheduler queue as `GateReason::Fresh`.

## 2026-10-28 — Stopping an active run must append `turn_settled` when `settle_stop` observes a terminal receipt

**Evidence.** `settle_stop` in `crates/talaria-workflow/src/runner/execute.rs` and `stop_confirms_settlement` in `crates/talaria-workflow/tests/runner_execute.rs`. Issue #421.

**Mechanism.** When `stop` interrupts an active run, `run_once` cancels the engine task and runs `settle_stop` to send `turn.interrupt` and poll `port.receipt` until each dispatched admission reaches `AdmissionState::Terminal`. Because the engine task and its `DurableBackend::reattach` loop were already aborted before `settle_stop` polled the receipt, nobody appended `Record::TurnSettled` before `Record::RunFinished` (`outcome: Aborted`). Sharing `settled_record` between `DurableBackend` and `settle_stop` writes the terminal `Record::TurnSettled` record into the journal before `RunFinished`.

**Generalizable rule.** When shutdown takes over turn settlement from a cancelled worker, the shutdown path must write the same durable settlement record before closing the journal.

## 2026-10-28 — Terminal hangup can wedge `crossterm`'s reader thread on EOF unless polling checks for `HUP` and bounds `join`

**Evidence.** `InputThread::drop` and `spawn_input` in `crates/talaria-tui/src/terminal.rs`. Issue #421.

**Mechanism.** When a pseudo-terminal master closes, the application's `SIGHUP` handler exits the event loop and drops `InputThread`. Inside `crossterm 0.28.1`, `UnixInternalEventSource::try_read` loops `while let Ok(read_count) = self.tty.read(...)` without breaking on `Ok(0)`, so an EOF wake on a revoked terminal can spin at 100% CPU inside `crossterm::event::poll` while `InputThread::drop` blocks indefinitely in `handle.join()`. Checking `poll` for `PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL` before each `crossterm::event::poll` call and bounding `InputThread::drop`'s wait before detaching allow the process to exit cleanly on terminal loss.

**Generalizable rule.** Guard blocking third-party terminal readers against revoked descriptors and bound shutdown joins when the process is already exiting.

## 2026-10-28 — Advisory `flock` locks survive across concurrent test `fork` calls until explicitly unlocked

**Evidence.** `probe_lock` in `crates/talaria-workflow/src/runner/runs.rs`, `RunJournal::drop` in `crates/talaria-workflow/src/journal/store.rs`, and `crates/talaria-workflow/tests/runner_runs.rs`. Issue #421.

**Mechanism.** BSD/POSIX `flock` locks are associated with the underlying kernel file description, not a single process or descriptor. When another test thread spawns a child subprocess (`Command::spawn`) while a test holds an `flock` on `run.lock`, the child inherits the open descriptor and keeps the lock alive until the child exits, even after the parent drops its `File`. Calling `file.unlock()` explicitly in `probe_lock`, `RunJournal::drop`, and lock-probing tests releases the kernel lock immediately regardless of concurrent descriptor inheritance.

**Generalizable rule.** Explicitly `unlock()` advisory file locks before dropping the descriptor whenever other threads in the process may spawn child processes.

## 2026-10-29 — A remote's symbolic HEAD and cached answer belong to its URL

**Evidence.** `changing_origin_does_not_trust_the_previous_origins_symbolic_head` and `default_branch_cache_tracks_the_current_origin_including_unknown_answers` in `crates/talaria-app/tests/review_git.rs`. Changing `origin` leaves `refs/remotes/origin/HEAD` pointing to the old remote; both successful and unsuccessful lookups can otherwise outlive the URL that produced them.

**Rule.** Associate default-branch answers with the current origin identity, and stop trusting an old symbolic HEAD after that identity changes.

## 2026-10-29 — Viewport calculations must use the text and renderer that are drawn

**Evidence.** `page_navigation_counts_the_same_tool_rows_that_are_drawn` and `search_highlights_occurrences_split_by_wrapping_and_expanded_controls` in `crates/talaria-tui/tests/pager_render.rs`. The tool renderer changes row counts, and control stand-ins can expand before wrapping; calculating against raw or differently rendered text makes navigation and search diverge from the visible rows.

**Rule.** Measure the final sanitized rendering and retain the mapping from source characters to displayed rows when navigation or highlighting depends on it.

## 2026-10-29 — Concurrent subprocess logs can interleave individual arguments

**Evidence.** The instrumented `listing_shares_one_origin_lookup_and_never_contacts_the_remote` test in `crates/talaria-app/tests/review_git.rs` lost a Git command in its argument count when concurrent wrappers appended each argument separately to one file. Giving each invocation its own log file preserves the complete records.

**Rule.** Record concurrent subprocess calls separately or append each complete call atomically.

## 2026-10-29 — Multi-provider resume verification and composer state after interrupting routed turns

**Evidence.** On candidate `da6907c`, all 84 Phase 5 acceptance rows passed in `docs/acceptance/v0.7.0/phase-5.md` and `docs/acceptance/v0.7.0/phase-5-evidence.md`, with the eleven operator rows recorded in [the Stage 3 acceptance comment](https://github.com/infiquetra/talaria/issues/273#issuecomment-6502424799). In the three-provider `review-branch` check (`ollama-cloud`, `deepseek`, and `gemini`), killing the terminal client and detached runner (`kill -9`) after three agents finished transitioned `workflow list --json` to `interrupted` within ten seconds. Resuming with a second frame recording (`rec2.jsonl`) exited 0 (`status="reviewed"`), recorded zero `session.create` or `prompt.submit` frames in `rec2.jsonl` for all three pre-kill finished keys (`malformed_rc=2`, `dropped_rc=2`), and matched settled admission-once token usage (`75405` tokens) across `workflow list --json`, `run_finished.spend.tokens`, and the `/workflows` progress view (`75,405 tok`, `cost unknown`).

**Mechanism.** When an interactive session routes a one-shot `ultracode` keyword prompt and the operator interrupts an in-flight turn to inspect `/ultracode status`, any queued or partially typed text in the composer remains buffered unless cleared before submitting the slash command. Waiting for the active turn indicator to clear and clearing the composer line (`Ctrl+U`) before sending `/ultracode status` ensures the slash command executes as a standalone command rather than appending to draft text. After the operator sitting, removing the temporary workflow skill and staging lock directory restored the profile baseline (`snap_cmp=0`, `cron_cmp=0`).

**Generalizable rule.** Clear any buffered composer text after interrupting an active turn before dispatching a slash command, and verify multi-provider workflow recovery against both frame-log request counts and settled admission receipts.

## 2026-10-29 — In-flight work can outlive a foreground session switch

**Evidence.** The delayed-detach loopback regression in `crates/talaria-app/tests/switch_flow.rs` lost a target completion that arrived after its snapshot but before installation. The rewind service regressions in `crates/talaria-app/tests/rewind_service.rs` showed an old retry advancing after another session was selected, and a failed retry returning its text to the new session.

**Rule.** Bind asynchronous work and recovery to its originating profile and session, and replay switch-target events against the installed snapshot's sequence cursor.

## 2026-10-29 — An unchanged memory value does not confirm an uncertain clear

**Evidence.** At Hermes `4d04303818b61bf3aa09278af48356315515965b`, `hermes_cli/web_server_memory.py` derives a non-secret field's `is_set` from its effective value, including defaults. The refused and unknown clear regressions in `crates/talaria-core/tests/memory_state.rs` exercise unchanged read-back and confirmed defaults.

**Rule.** Keep an uncertain clear pending when its effective value is unchanged; only a successful reply or changed read-back can confirm it.

## 2026-10-29 — Coverage counters change a frame-time measurement

**Evidence.** `review_timing::keystroke_budget_while_gh_sleeps` measured p95 at 18–20 ms under `cargo llvm-cov` and 1–2 ms in the same uninstrumented test binary on the same host. Its 16 ms budget failed only with instrumentation in those paired runs.

**Rule.** Enforce frame-time budgets in the normal test run; exclude that timing measurement when coverage counters are active.

## 2026-10-29 — Cargo discovers imported integration suites independently

Background, builtin registry and live workflow wrappers imported complete test files that Cargo
already discovered as integration targets. Compiler-collected inventories identify 55 repeated
registrations, including two ignored live fixtures. Keep the original suites and the unique process,
service and detached workflow cases; both output properties retain their 256-case budgets and live
ignore policies stay unchanged. Bounded acceptance commands must select the canonical targets.
No shared helper extraction is needed; ignored copies provide no default test-execution saving.

Rule: compare crate, original source case and configuration before removing a wrapper, and preserve
unique cases and per-property budgets rather than treating registration counts as generated cases.

## 2026-10-29 — Preserve raw payloads for streamed tool events

**Evidence.** The recorded `stream_tool_turn.frames.jsonl` includes `tool_call_id` and `is_error`, while the generated tool payload types omit those keys. The headless stream tests also exercise a stamped tool event with only the fallback identifier; typed decoding alone rejected that event before its raw payload reached the projector.

**Rule.** Preserve the validated event envelope and original payload through live delivery and replay when projecting stream events; use the raw payload for tool identifiers and error flags.

## 2026-10-29 — P6-03 kanban wire columns do not define a card's status

**Evidence.** At Hermes `4d04303818b61bf3aa09278af48356315515965b`,
`plugins/kanban/dashboard/plugin_api.py::get_board` files an unknown task status in
`todo`; `kanban_workflow.py::DEFAULT_WORKFLOW` separately defines ordered columns and
manual destinations. `kanban_db_context.py::_ctx_parent_results` skips archived parents,
even though they satisfy the scheduler's dependency gate.

**Rule.** Regroup cards by their own status, load move destinations from the workflow,
and warn that archiving a parent releases children without a result handoff.

## 2026-10-29 — Await order is part of the compiled graph

**Evidence.** The engine exposes the canonical call ID on `AgentRequest`; a backend
reply deferred by one yield distinguishes awaited sequential calls from outstanding
parallel siblings. The compiler uses both those control batches and prompt markers,
then completes an unassigned root only after every card and link exists.

**Rule.** Preserve both data dependencies and awaited order, and gate root staging on
the explicit `default_assignee`, never its resolved fallback.

## 2026-10-29 — A paused clock does not complete socket input

**Evidence.** `kanban_rest::tail_advances_cursor_and_reconnects` uses real loopback
sockets and paused Tokio time. Its bounded `drive_until` polls input until the upgrade
or ping is observed; one scheduler yield alone could leave the mock's read pending.
The independent test author retained the 50 ms and 30 s advances and the exact ping
count, and repeated the corrected test twenty times successfully.

**Rule.** In paused-time transport tests, observe the socket operation before asserting
a timer's effect; keep production connection deadlines intact.

## 2026-10-29 — Cargo install compilation has its own cache identity

Evidence: the cache policy tests bind both locked cargo-typify installs to one isolated target/build
directory and preserve installation after cache miss, hit or error. The tool key includes the
published crate and packaged-lock checksums, compiler, host image, flags and fixed install policy.
Home Cargo configuration, unsupported overrides and unsafe paths disable only the optional cache.
Compiler outputs remain executable input from trusted producers; a version check is functional
qualification, not binary attestation. Actual fresh-state reuse and hosted transport need measurement.

Rule: cache tool compilation separately from installed state, bind effective inputs, and keep the
original locked installation and its failures mandatory.

## 2026-10-29 — Configuration refusal must match the complete hash-input prefix

Evidence: synthetic `config*` files, directories and links to dummy credentials now trigger typify
cache refusal with content reads forbidden. Metadata failures and parent aliases also refuse;
configuration added after admission cannot enter the new role's shared content-hashing path.

Rule: refuse the full configuration prefix by metadata and exclude it from unsupported content
inputs; checking only conventional filenames leaves nonstandard names and links uncovered.

## 2026-10-29 — Remote tickets, optional protocol echoes and rotating refresh credentials

**Evidence.** Hermes commit `4d04303818b61bf3aa09278af48356315515965b`,
`hermes_cli/web_server_chat.py:265-281`, `gateway/run_api.py:327-351`,
`hermes_cli/dashboard_auth/routes.py:569-617`, and
`hermes_cli/dashboard_auth/refresh_singleflight.py:26-27`; the remote authentication and
connection suites in `crates/hermes-client/tests/`.

**Mechanism.** Query tickets admit a host-scoped session without a protocol echo. Ticket
subprotocols additionally require a loopback peer. An authorization code is consumed before
proof-key validation and is never safe to retry after an uncertain exchange. Refresh must
re-read the file, serialize concurrent requests within the process, and save the successful
response before using its bearer. Identical strings are valid for stateless providers.
There is no cross-process lock: a second process can hold an old rotating refresh token
beyond Hermes's 30-second success cache and invalidate the session. The re-read narrows that
gap but cannot close it.

The gated mock has two explicit shortcuts: `/mock/approve` and auto-approval replace the
real provider round trip, and ticket subprotocols are always refused to model a non-loopback
proxy peer. Mock success does not verify the operator's tunnel. The live probe and ignored
live round trip remain operator prerequisites.

**Generalizable rule.** Keep authentication retries specific to the endpoint: never retry
one-time redemption; persist refresh before use; mint a fresh ticket for every connection.

The authentication tests combine real socket readiness with Tokio's paused clock. Automatic
clock advancement can otherwise fire a network deadline before the operating system reports
ready I/O. A bounded test-support guard keeps the runtime active while HTTP I/O is pending;
explicit `advance()` still exercises the timeout. Production builds have no such guard.

## 2026-10-29 — Migration notices must follow the current loader

**Evidence.** Running the default Python-era configuration through the current loader and key map produced 25 notices. The loader now accepts reduced motion and the paste-line limit, and the current key map has three documented form and commit exceptions for Ctrl+S.

**Mechanism.** Later configuration and modal-key work changed the behavior assumed by the earlier migration outline.

**Rule.** Derive migration rows, exact notices, and key tables from the current loader and key map rather than a historical estimate.

**Verification.** The documentation suite initially failed all 10 cases with missing pages; after the pages and test-harness corrections it passed all 10. The existing configuration and key-map documentation checks also passed.

## 2026-10-30 — Fleet backends report through one owner

The merged ACP adapter owns `FleetHandle` and exposes a cloneable `FleetReporter`. Reconciling
live terminal discovery against that seam retained ACP permission responders and transcript
rendering while publishing Herdr observations through the same registry input and application
notification channel. The mapping, mixed-backend wire, and owner-routing tests cover both paths.

Rule: share a backend's reporting endpoint rather than cloning task ownership or creating a
second registry when another fleet source is added.

## 2026-10-30 — Cancellation groups must distinguish independent validation runs

Successful native CI job `123864468292` took 46m58s and Bench job `123864467835` took
18m1s. CI now has 90-minute ceilings; contract generation and drift have 30-minute ceilings.
Bench retains its existing 30-minute ceiling and exact workflow assertion, with 11m59s above
that successful sample. These samples do not establish a cold or warm execution maximum.
Workflow name, workflow-file ref and PR number identify cancellable runs only when PR/ref
metadata is present. Other events use run ID and attempt with cancellation disabled, keeping
scheduled and manual drift independent. Release serialization stays unchanged. Workflow edits
invalidate the existing workflow-bound cache identity without relaxing its inputs.

Rule: cancel only superseded validation for the same PR and workflow/ref; give independent runs
distinct groups and preserve measured deadline headroom without assuming a cache hit.

## 2026-10-31 — Create diagnostic fixture directories with private permissions

The locked tempfile 3.27.0 Unix implementation defaults to directory mode 0777 subject to
umask. A 022 umask therefore permits 0755, while the ACP fixture trace guard requires no
group or other permissions. Requesting 0700 through the builder establishes that contract at
creation for the diagnostic fixture. The failed hosted runs did not record their directory
mode, so this source-level mismatch does not establish the cause of their missing trace.

Rule: request private directory permissions at creation when diagnostics depend on them.

## 2026-10-30 — Release-candidate runner gates must isolate runner login names, Herdr tab environments, and narrow split-pane hints

**Evidence.** GitHub Actions `release-candidate.yml` (`rc-linux` run `41153876185`), `tools/release/doc-scan.sh`, `tools/release/gates.tsv`, and `tools/smoke/src/{screen2a,steps2a,steps2b,steps4a,steps4b,screen5}.rs`.

**Mechanism.** On Ubuntu GitHub Actions runners, `USER` and `LOGNAME` default to `runner` (six characters), which caused `doc-scan.sh` to match the ordinary English word `runner` across workflow documentation (`docs/workflows/runner.md`). Separately, when `smoke` creates a new Herdr tab (`herdr tab create`), the tab's shell inherits the Herdr daemon's environment rather than the caller's `HERMES_HOME`, so a gateway running in a dedicated test home requires `--talaria` to be wrapped in a non-`exec` launcher script that exports `HERMES_HOME` when unset. Finally, in a 107-column Herdr tab (and 53-column or 26-column split panes), prompts, notices, and file labels longer than the inner box width wrap across rows or truncate with `…`.

**Generalizable rule.** Treat the GitHub Actions default login `runner` as unset during literal login scans (without exporting empty `USER=""` or `LOGNAME=""` into workspace test processes where `"".contains("")` is true), pass caller-scoped `HERMES_HOME` into newly spawned multiplexer tabs via a child-process launcher script, and match width-truncated or hard-wrapped terminal rows across normalised line joins when panes are narrow or split.

- Hermes v0.22.4 toolset changes can reach some existing sessions on resume or a following session's next turn, while other policies stay frozen ([issue #467](https://github.com/infiquetra/talaria/issues/467#issuecomment-6590474428)). Rule: qualify existing-session timing when describing saved toolset changes.


## 2026-11-04 — Keep TOML spans through semantic validation

The pinned `toml` version reexports `Spanned` and supplies spans for map keys and values, including
quoted dotted element names. Deserializing first into a plain table loses the information needed
to identify a misspelled token's location. The theme parser retains spans until semantic validation
so unknown keys and invalid values can name their key, line and column.

Rule: preserve parser spans until strict configuration validation has finished.

The reasoning renderer previously added dim whenever its foreground was unset. A focused
runtime probe showed that colour-off therefore overrode a file's explicit `dim = false`.
Applying that fallback only to an entirely default style preserves authored attributes and the
legacy no-file look.

Rule: presentation fallbacks must distinguish an untouched style from an authored colourless one.

## 2026-11-02 — Remote voice includes automatic effects

Hermes v0.22.4 `tui_gateway/methods_voice.py` owns one microphone and speaker per gateway process. Talaria also creates voice effects when a session opens and when a reply completes, independently of `/voice` and push-to-talk. The remote routing tests cover the explicit actions and repeated read-aloud.

Rule: carry connection locality to the application and guard both user actions and background voice execution.

## 2026-11-04 — Audio relay requires its own request limits

Hermes v0.22.4 accepts up to 25 MiB of captured audio and returns synthesized audio
as a base64 data URL. The existing remote JSON request caps responses at 1 MiB and
times out after 15 seconds; its limits are unsuitable for audio.

Rule: give audio requests separate bounded sizes and deadlines without widening the
limits of unrelated requests.

## Client speech cutoff release check

Measure the interval from the stop key event to quiet output on a real macOS device.
Record the measured value and device in the release evidence. The target is under
100 milliseconds; process exit and tests using fake helpers do not measure device
buffer latency.

## Fleet voice and terminal identity

Herdr routes to the selected pane identifier and checks whether a pane remains blocked
before answering; it does not identify the process currently occupying that pane.

Rule: keep the recorded target fixed and require Enter before sending a fleet transcript.
## Work panel values need their own evidence

**Evidence.** The pinned goal snapshot carries an explicit verdict, while child snapshots carry
a model but no per-child effort. A later goal snapshot may omit a finished goal altogether.
**Rule.** Retain an explicit finished verdict for the session and never infer child effort from a
parent or a configured default.

## Menu focus takes Escape before the composer

The menu key tests and the running-turn layout test distinguish closing a dropdown from
returning focus; neither operation should reach the turn interrupt action.

Rule: route focused menu input before composer and turn controls.

## 2026-11-05 — Preserve the legacy empty NO_COLOR exception

The `rewind_theme` call in `crates/talaria-cli/src/run.rs` uses
`std::env::var_os("NO_COLOR").is_none()`. An empty variable therefore disables the original
rewind colours. The `depth` function in `crates/talaria-tui/src/theme/detect.rs` checks for a
non-empty `NO_COLOR`, so an empty variable does not disable other views. The frozen
`view_colours_default::rewind_palette_follows_the_legacy_no_color_rule` check captures the
original coloured palette and its bold-warning/plain-accent alternative. A selected theme
file instead takes the resolved depth constraint consistently across all views.

Rule: preserve a documented compatibility exception on the no-file path; normalising it
requires a separate behaviour decision.

## Theme coverage includes unstyled spans and decoration sites

The colour sweep found raw spans in command replies, background output, shell output and
context check marks that remained at terminal defaults after the semantic palette fields
were mapped. The frozen themed-view checks exercise those cells as well as independent
element overrides. The source inventory also found escaped composer glyphs and frames in
shared picker/fleet modules, beyond a literal-glyph search of the original view list.

Rule: apply a view's ordinary text style to raw spans, pass chrome at its drawing site, and
keep Markdown content glyphs outside decoration transforms.

### Inline themes inherit the terminal background

Paper's disabled colour `#716551` measures approximately 4.67:1 against its `#eee8dc` surface
using the theme contrast function. Inline rendering leaves the terminal background untouched.

Rule: measure authored palette pairs, and inspect light and dark themes on both terminal backgrounds.

## 2026-11-13 — Test consolidation changes names and process identity

**Evidence.** Application child harnesses select tests with `--exact`, while the
Agent Client Protocol (ACP) fixture trace selects its case through an environment
marker. Moving a suite adds a module prefix to the compiled test name; the trace
still expects the leaf name. Application layout/model fixtures also used process identifiers in paths,
which cease to distinguish suites after consolidation. Their fixtures now own
temporary directories. Property-test regression files move beside their source
modules so saved failures remain discoverable.

Rule: verify every exact child destination against the compiled inventory, keep
independent fixture selectors intact, and give each fixture its own directory.

**Evidence.** The terminal's cold Markdown suites assert initial highlighter
state, and application editor/suspend suites install process-wide signal
handlers. Serialization does not reset either state. Those suites retain their
standalone binaries; ordinary suites share only test-free helpers.

Rule: preserve a process boundary when a suite depends on initial global state
or installs a persistent handler.

## 2026-11-13 — A resize model that predicts the terminal is right for one terminal only

**Evidence.** `crates/talaria-tui/src/terminal.rs` (`resize`, `park`, `clear_at_cursor`,
`reserve`); `crates/talaria-tui/tests/integration/resize_anchor.rs`. Measured with cursor
position reports in herdr core 0.1.21 (libghostty-vt): growing from 41 to 43 rows left the
cursor on its row while blank rows lay below it and moved it only when it stood on the last
row; narrowing from 200 to 145 columns moved the cursor down by the rows that wrapped above
it. `alacritty_terminal` pulls rows back on every grow and keeps the cursor's row.

**Mechanism.** `resize` computed where one terminal's rules put the viewport and cleared from
that row by absolute address. Under other rules the clear starts on the wrong row: too low
leaves the first rows of the old live region (two composer rows for each two-row grow), too
high erases committed lines. Every terminal keeps the cursor on its cell. With the cursor
parked on the viewport's first row, clearing from the cursor's row and making room with
newlines needs no prediction. The 2026-10-23 limit "with less scrollback than a grow assumes,
stale live rows stay above the viewport" is gone; the limits about a shrink below the live
region and quick resizes remain, and a resize under an overlay now places the viewport on the
bottom rows.

**Generalizable rule.** After a size change, reach the live region from the cursor, never
from a computed row, and test a renderer against one terminal that pulls scrollback back and
wraps and one that does neither.

## 2026-11-13 — Register acceptance directories and scrub runner suffixes

**Evidence.** The `python_and_node_toolchain_files_are_gone` check in
`crates/talaria-cli/tests/repository.rs` rejected the new v0.8.1 acceptance record.
`tools/release/doc-scan.sh` also found 31 runner host suffixes in the v0.7.0
acceptance transcripts.

**Mechanism.** `REMOVED_PATHS` blocks `docs/acceptance/` unless each release
directory has an explicit `:(exclude)docs/acceptance/vX.Y.Z/` entry. The document
scanner checks `hostname -s` dynamically, with no allow-list, so an old transcript
can fail when a different machine checks or releases the build.

**Generalizable rule.** Register each release acceptance directory explicitly and
scrub runner host suffixes to `t70-c1-<host>` when assembling transcripts,
regardless of which machine will check or release the build.

## 2026-11-19 — Launch git children take the review path's config hardening

**Evidence.** On git 2.43.0, `git status` ran a repository `core.fsmonitor` program until `-c core.fsmonitor=false` was present, and `git config --get core.sshCommand` inside the repository returned the worktree or local value ahead of global. `GIT_SSH_COMMAND` overrode that value. `GIT_SSH` and a global or system `core.sshCommand` did not: the repository command ran instead. `git config --global` and `git config --system` from `/`, with `GIT_DIR` unset, did not read `.git/config`. Tests `launch_git_fsmonitor_never_runs`, `launch_git_repo_ssh_command_cannot_run`, `launch_git_ssh_command_env_is_preserved`, `launch_git_global_ssh_command_is_preserved`, `launch_git_system_ssh_command_is_preserved`, `launch_git_ssh_program_is_preserved`, `launch_git_ssh_program_path_with_spaces_is_one_word`, `launch_git_included_global_ssh_command_is_preserved`, `launch_git_home_gitconfig_overrides_xdg`, `launch_git_nosystem_ignores_system_ssh_command`, `launch_git_fsmonitor_override_ignores_positional_pair`, and `launch_git_probe_ignores_parent_git_dir` in `crates/talaria-app/tests/integration/worktree_git.rs`.

**Mechanism.** The review path already prefixes every child with `-c core.fsmonitor=false`. The launch runner did not, and it treated any hit from `git config --get core.sshCommand` as the operator's ssh command, so a repository value suppressed `BatchMode` and executed on `fetch` and `ls-remote`. `Command::envs` does not erase inherited `GIT_DIR`, and `git config --global` skips includes and reads only one of the two global files. The probe therefore clears the child environment, rebuilds it without repository-selection or command-scope variables, and runs one `git config --includes --show-scope --null --get-all` outside any repository. The last `system` or `global` value is pinned with `-c`. `GIT_SSH` is shell-quoted first because it is an executable path, not shell syntax. `GIT_SSH_COMMAND` is left untouched because it already wins over config. A positional `-c core.fsmonitor=false` after the subcommand does not count as the override.

**Generalizable rule.** Every git child that can see a repository's config carries `-c core.fsmonitor=false` before the subcommand, and a network git child pins `core.sshCommand` from the operator's environment or from system and global config only, read with includes from a cleared environment.

## 2026-11-26 — Validate the value that reaches the sink

**Evidence.** `crates/talaria-app/src/attachments.rs` and
`crates/talaria-app/tests/integration/attachments_routing.rs` cover collapsed paste expansion,
trailing punctuation and `:N` or `:N-M` line selectors on credential references.
`crates/talaria-cli/src/workflow.rs` applies the terminal sanitizer to human-readable workflow
JSON while preserving its multiline layout.

**Mechanism.** The composer checked credential-looking file references before expanding collapsed
pastes, so the text sent to Hermes could differ from the text that passed the guard. The guard also
compared the display token instead of the underlying path grammar. Workflow results had the same
boundary error in another form: untrusted JSON strings reached the terminal after formatting but
before terminal-control neutralization.

**Generalizable rule.** Normalize and validate the final value immediately before submission or
display, after every expansion and display-only suffix has been removed.

## 2026-11-26 — Read-only Git commands still execute repository programs

**Evidence.** `crates/talaria-workflow/src/worktree/git.rs`,
`crates/talaria-workflow/src/worktree/git/save.rs` and
`crates/talaria-workflow/src/runner/leftover.rs` share a regression test that installs repository
clean and smudge filters plus a hook, then verifies Talaria's status and worktree operations do not
run any of those programs.

**Mechanism.** Git status and diff can invoke clean filters while determining whether a file is
modified. Worktree operations can invoke hooks. Disabling filesystem monitors alone therefore does
not make a repository inspection non-executable. Talaria now disables hooks, signing, filesystem
monitors, untracked-cache programs and repository-scoped filter drivers while retaining the
operator's system and global filters.

**Generalizable rule.** Treat every Git command that reads an agent-writable repository as a
program-execution boundary, including status, diff and dry-run inspection.

## 2026-11-26 — File validation needs bounds, containment and stable identity

**Evidence.** `crates/talaria-workflow/src/journal/reader.rs`,
`crates/talaria-workflow/src/journal/record.rs`,
`crates/talaria-workflow/src/journal/run_dir.rs`,
`crates/talaria-workflow/src/runner/resolver.rs`,
`crates/talaria-workflow/src/runner/execute.rs` and `crates/talaria-cli/src/workflow.rs` reject
invalid script hashes, special or oversized files, escaping nested-script paths and files whose
identity changes during a read. The same bounded readers cover top-level scripts, resumed scripts,
nested scripts, journals, declared reports and workflow argument files. On Unix, attacker-controlled
inputs are opened nonblocking and without following a final symlink. Their unit and integration
tests cover oversized journals, scripts and argument files, symlinks, named pipes and parent or
absolute paths.

**Mechanism.** A hash-shaped value used as a path component is safe only when its grammar is
validated. A path that was regular or contained before opening can change before or during the
read. A named pipe introduced in that interval can block the runner indefinitely, and an otherwise
valid regular file can still exhaust memory. The workflow readers now bind each assumption to the
actual read with canonical containment, nonblocking and no-follow opens, byte limits and
before-and-after identity checks.

**Generalizable rule.** For every untrusted local file, validate the name, contain the canonical
path, reject non-regular files, cap the read and verify that the opened object did not change.

## 2026-11-26 — Deferred prompt actions carry their owning session

**Evidence.** `crates/talaria-tui/src/prompts/mod.rs`,
`crates/talaria-tui/src/prompts/stack.rs`, `crates/talaria-cli/src/run.rs` and
`crates/talaria-tui/tests/integration/prompt_cards.rs` retain the prompt card's session identifier
through the Ctrl+C outcome and refuse to interrupt a different foreground session.

**Mechanism.** The prompt stack can display a request owned by a background session while another
session is in the foreground. Converting Ctrl+C directly into a foreground interrupt discarded the
only identity that distinguished those sessions.

**Generalizable rule.** A deferred action must carry the identity of the object it authorizes all
the way to the side effect; never substitute the currently focused object.


## 2026-12-02 — Migrating RFC 3339 timestamps from `chrono` to `time` requires explicit leap-second, UTC-overflow, and formatting parity

**Evidence.** PR #806 (commit `446719da`, closes #800) retired `RUSTSEC-2025-0134` (`rustls-pemfile`) and `RUSTSEC-2026-0543` (`chrono`) across 32 files (`deny.toml`, `crates/hermes-client/tests/support/mock_gated.rs`, `crates/talaria-workflow/src/staffing/roster.rs`, `crates/talaria-workflow/src/schedule/scheduler.rs`, and `crates/talaria-cli/tests/flight_cli.rs`, which also dropped `iana-time-zone-haiku` from its exact `cc` reverse-dependency set once `chrono` left `Cargo.lock`). C1 code review reproduced two edge-case regressions on the first pass: `time`'s default `Rfc3339` parser rejected valid `:60` leap-second resets, and converting a future negative-offset timestamp crossing year 9999 into UTC failed without `large-dates`, causing `roster.rs` to drop the reset and report a rate-limited account ready.

**Mechanism.** `chrono::DateTime::parse_from_rfc3339` accepts leap seconds and represents wider date ranges than `time::OffsetDateTime` without `large-dates`. `time`'s built-in RFC 3339 formatter also differs from `chrono`'s `SecondsFormat::AutoSi` (0/3/6/9 subsecond grouping) and `SecondsFormat::Secs` (whole-second truncation). Rounding a parsed leap second up to the next representable instant, clamping UTC offset overflow to `PrimitiveDateTime::MAX.assume_utc()` (9999-12-31T23:59:59.999999999Z), and using a dedicated formatter preserved byte-compatible wire and journal timestamps while removing both unmaintained crates.

**Generalizable rule.** When replacing a date/time crate in persisted or wire-facing code, test leap seconds (`:60`), offset conversion near year-range limits, `Duration::MAX` arithmetic, and subsecond formatting precision explicitly.

## 2026-12-02 — Status-command shutdown must reap process groups after `SIGKILL` and abort timed-out pipe readers

**Evidence.** PR #801 (commit `7d28926f`, closes #797) updated `crates/talaria-tui/src/status/command.rs`, `crates/talaria-tui/tests/integration/status_command.rs`, and `crates/talaria-tui/tests/status_support/mod.rs`. All 13 `status_command` integration tests passed with zero `LEAK` warnings under `cargo nextest` and across 20 consecutive `cargo test` runs.

**Mechanism.** Two separate leaks caused nextest to see inherited or child pipes stay open past test exit: in production, `stop_politely` returned immediately after sending `SIGKILL` without reaping the child or polling process-group `ESRCH`, `drain` dropped timed-out pipe `JoinHandle`s without aborting the tasks, and `run_command_shared` checked the stopping flag only after spawning; in the integration test, the `bystander` subprocess inherited runner stdio and killed only the shell leader rather than its process group, leaving `sleep 1` holding stdout/stderr open.

**Generalizable rule.** Process-group shutdown is incomplete until the leader is reaped, the process group reports `ESRCH` (or hits an explicit reap bound), and timed-out pipe tasks are aborted; test helpers that spawn background bystanders must use `Stdio::null()` and process-group teardown.

## 2026-12-02 — Theme provenance must be tracked at load time, not inferred from built-in names

**Evidence.** PR #804 (commit `af0228ca`, closes #798) added explicit `ThemeSource` provenance (`BuiltIn` vs `File`) across `crates/talaria-core/src/appearance.rs`, `crates/talaria-app/src/theme_file/load.rs`, `crates/talaria-app/src/appearance.rs`, `crates/talaria-tui/src/theme/file.rs`, and `crates/talaria-cli/src/run.rs`.

**Mechanism.** Only `reserved_id` names (`terminal`, `dark`, `light`, `ember`, `paper`) ignore on-disk files; curated built-in themes such as `homebrew` can be overridden by a user TOML file on disk. Guessing provenance from `builtin_description(id)` after loading would mislabel user overrides as built-in, while unconditionally formatting `themes/<id>.toml` misreported bundled themes when `themes/` was empty.

**Generalizable rule.** Record source provenance where the loader resolves precedence instead of re-deriving it from the identifier at display time.

## 2026-12-02 — Removing a draft-prefix guard requires updating every layer and centralizing command eligibility

**Evidence.** PR #805 (commit `b8287d49`, closes #799) enabled `@` workspace reference completion inside `/` slash-command argument drafts across `crates/talaria-core/src/commands/local.rs`, `crates/talaria-core/src/attachments/mention.rs`, `crates/talaria-app/src/attachments.rs`, and `crates/talaria-cli/src/run.rs`.

**Mechanism.** Five independent `draft.starts_with('/')` guards existed across `talaria-core`, `talaria-app`, and `talaria-cli` (mention query, edit, key routing, and open-popup predicate). Centralizing slash eligibility in `talaria-core` (`slash_allows_mentions`) aligned all five sites so non-local Hermes/skill commands and prompt-forwarding local commands (`/btw`, `/queue`/`/q`, `/steer`/`/s`) allow `@` completion after whitespace while fixed-argument local commands (including `/cd`, `/theme`, `/skin`, `/thinking`) and command-token `@` stay excluded. Submitted `@file:` tokens pass through verbatim because Hermes v0.23.3 expands context references server-side on prompt turns.

**Generalizable rule.** Keep draft-grammar eligibility predicates in `talaria-core` and call the shared predicate from every app and CLI routing gate rather than duplicating string-prefix checks.

## 2026-12-07 — A file lock released only by closing its file can stay held while another thread starts a child process

**Evidence.** Issue #819. `prune_tests::a_candidate_that_changes_between_the_preview_and_the_removal_is_kept_with_the_reason` in `crates/talaria-workflow/src/runner/worktrees.rs` failed once in seven runs under `cargo test`: after the test dropped the file that held `run.lock`, the next prune still reported "a runner holds the run's lock". A standalone probe (four threads starting `true` in a loop while the main thread locks a file, closes it, reopens it and tries the lock) found the lock still held in 1,040 of 3,000 rounds when the file was only closed, and in 0 of 3,000 when it was unlocked first. With `File::unlock` before every close in the tests and on the early returns of `judge_completed`, 25 of 25 repeat runs of the 86 pause, prune and worktree unit tests passed.

**Mechanism.** A file lock belongs to the open file, not to the descriptor that took it. A child process forked by any thread holds a copy of every descriptor until it replaces itself with the new program, and only then does close-on-exec drop the copy. Closing the file in the parent during that window leaves the lock held by the child's copy. The test binary runs tests on threads, and the worktree tests start `git` constantly, so the window is hit often.

**Generalizable rule.** Release a file lock with an explicit unlock before closing the file; closing alone is not a release in a process that starts child processes from other threads.

## 2026-12-07 — A request file its reader clears exactly once needs a recheck by every writer

**Evidence.** Issue #819. `request_pause` in `crates/talaria-workflow/src/runner/control.rs` and the test `gate_tests::a_run_that_ends_while_its_pause_is_written_keeps_no_request`, which ends the run between the publication of `control/pause.json` and the publisher's last check.

**Mechanism.** A runner records the end of its run and then removes the pause and stop requests it can see, once (`clear_transient_controls` in `crates/talaria-workflow/src/runner/execute.rs`). A command that checks "is the run live" and then writes the request can pass its check before the end is recorded and write after the runner's one clean-up, which leaves a pause request on a finished run for ever. Checking first cannot close this, because the check and the write are two steps.

**Generalizable rule.** When the reader of a shared request file cleans it up exactly once, every writer checks the state again after writing and takes its own request back when the reader has already gone.

## 2026-12-07 — The run summary cannot be read while the reader holds the run's own lock

**Evidence.** Issue #819. `judge` and `read_held` in `crates/talaria-workflow/src/runner/worktrees.rs`: the status comes from `summarize_run` before `run.lock` is taken, and what it said is then read again from `journal.jsonl` and `outcome.json` with the lock held. `prune_tests::a_run_whose_record_changes_while_pruning_keeps_every_worktree_still_there` changes each record, and replaces the lock file, between the judgment and a removal.

**Mechanism.** `summarize_run` learns whether a runner is there by trying the run's lock, so a process that already holds the lock reads its own run as running. The status therefore has to be read first, without the lock, and a status read without the lock is stale by the time the lock is held. Reading the records a second time under the lock is what makes the judgment hold, and comparing them again before each removal covers a writer that does not honour the lock.

**Generalizable rule.** A decision that will be acted on under a lock is made from what is read under that lock; a summary read before the lock only selects candidates.

## 2026-12-07 — `git worktree remove` deletes ignored files it never checked, so a clean check before it proves nothing

**Evidence.** Review of PR #834 (issue #819). `remove_set_aside` in `crates/talaria-workflow/src/worktree/git/manage.rs` and the test `a_file_written_after_a_prune_examined_the_folder_is_not_deleted_with_it`, which failed against the first version of prune with the folder removed and the file gone.

**Mechanism.** Without `--force`, `git worktree remove` looks for changed and untracked files and refuses when it finds any. It does not look at ignored files, and then deletes the whole folder. Prune examined the folder with `git status --ignored`, ran several more Git commands, and then called `git worktree remove`. A file Git ignores that an editor saved in between, an environment file for instance, went with the folder. No second check before the removal can close this, because the folder stays reachable by its path while the removal runs.

**Generalizable rule.** Before a removal that deletes more than its own check covers, move the folder out of the path writers use, check it there, and remove it from there.

## 2026-12-07 — A request written to a file is not in force until its reader reads it, so read it where it is enforced

**Evidence.** Review of PR #834 (issue #819). `PausingGate::holds` in `crates/talaria-workflow/src/runner/control.rs` and the integration test `a_turn_freed_the_moment_pause_succeeds_lets_no_waiting_turn_start`, which failed six times out of six before the change with the waiting turn admitted.

**Mechanism.** The runner copies `control/pause.json` into a flag in memory every 250 ms, and the admission gate looked only at the flag. `workflow pause` returned success as soon as the file was written. A turn that became free in the up to 250 ms before the next copy was admitted although the person had been told the run was paused. Waiting in the command for the runner to acknowledge would have fixed the report and left the same window for the progress view's pause key. The gate now reads the file itself each time it is about to admit a turn, through the one reader the runner's own copy uses, so the two cannot disagree for long.

**Generalizable rule.** When a command reports a request as made, the code that enforces the request reads it at the moment of enforcement, not from a copy that is refreshed on a timer.

## 2026-12-07 — A path joined through a folder the program did not check can leave the place it was meant for

**Evidence.** Review of PR #834 (issue #819). `control_folder` and `remove_request` in `crates/talaria-workflow/src/progress/control.rs`, and the test `gate_tests::a_control_folder_that_is_a_link_is_never_written_through_or_cleared`. The first version of the two commands deleted a file outside the run when `control` was a link; the run that showed it is recorded in the PR.

**Mechanism.** `run_dir.join("control").join("pause.json")` names a file inside the run only when `control` is a real folder. When it is a link, the operating system follows it, and removing "the run's pause request" removes a file wherever the link points. Clearing a request left on a finished run made this reachable from a command whose only argument is a run. The control folder is now required to be a folder of the run itself, the removal goes through a handle on that folder opened without following a link, and a request that is itself a link is refused and left where it is.

**Generalizable rule.** Before writing or removing through a folder that anyone can replace, prove the folder is the real one, and where the system allows it act through a handle on it and not through its name.

## 2026-12-12 — A shared Boolean fallback can turn prompt history back on

**Evidence.** In `crates/talaria-app/src/config.rs`, the test
`privacy_errors_apply_after_both_sections_and_preserve_other_keys` covers both privacy
settings. The interactive test `broken_settings_keep_prompts_out_of_recording_and_history`
in `crates/talaria-cli/tests/flight_capture.rs` found full recording and a history file after
submitting a prompt with broken settings.

**Mechanism.** History saving and Herdr state reporting shared a Boolean parser that kept
both defaults on a type error. Only history saving needs the privacy fallback. Applying
the recording and history overrides after parsing both sections also prevents a later
valid setting from undoing the other setting's protection.

**Generalizable rule.** Decide error handling by what a setting permits, then test the
combined result after all related settings have been read.
