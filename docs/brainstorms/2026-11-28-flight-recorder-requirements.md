---
date: 2026-11-28
topic: flight-recorder
capability: brainstorm
activity: brainstorm-flight-recorder-20261129T025400Z
maturity: requirements-ready
source: docs/ideation/2026-11-28-flight-recorder-observability-ideation.md (Survivors #1-#7)
---

# Brainstorm: Talaria Flight Recorder (`v0.9.5`)

## Summary

Deliver an always-on, fail-closed redacted Flight Recorder in Talaria `v0.9.5` that captures commands, terminal inputs, rendered screen states, application reducer transitions, multi-transport wire traffic, child-process lifecycles, and errors into a portable Flight Bundle so AI coding agents and operators can reconstruct, query, and turn any session defect into a regression test. Isolate the bundle engine in a zero-Talaria-dependency workspace crate so it can be extracted for sibling applications after `v0.9.5` dogfooding.

## Problem Frame

Today, wire recording in Talaria requires passing `--record <PATH>` ahead of time and captures only a single foreground WebSocket (`docs/formats/frame-log.md`). When intermittent defects, UX stalls, keychord misfires, layout clipping, REST dashboard errors, auxiliary socket drops, subprocess failures, or panics happen during normal daily-driver or automated agent runs, critical evidence vanishes.

Even when `--record` is passed, an AI debugging agent cannot see what keys were pressed or swallowed, which overlay owned focus, what local status notices appeared and expired, what HTTP or child-process calls ran, or what cells actually rendered on the terminal screen. Making end-to-end session recording automatic, public-safe, and token-efficient before `v1.0.0` turns every dogfooding run into structured diagnostic ground truth.

## Actors

- `A1.` **AI Debugging / Coding Agent:** Consumes Flight Bundles via `talaria flight` commands to reconstruct causal chains, inspect rendered screen states, and generate deterministic regression fixtures within tight context-window token budgets.
- `A2.` **Interactive Operator:** Runs Talaria daily with zero extra flags, bookmarks live anomalies via `/mark`, inspects or purges local flights, and exports scrubbed incident bundles when filing issues.
- `A3.` **Headless / Automation Runner (`-p`, `--bg`, workflows, seat orchestrators):** Executes non-interactive turns and workflows whose parent/child runs correlate back to one traceable flight lineage without port binding or lock contention.

## Key Decisions

- **Release Target & Packaging:** Ship pre-1.0 in **`v0.9.5`** inside a standalone, zero-Talaria-dependency workspace crate (enforced by layering tests) implementing portable **Flight Bundle v1**, paired with a tracked follow-up issue (`#785`) to extract the crate for broader cross-application reuse once proven in `v0.9.5` dogfooding.
- **Always-On Full Local Black Box:** Record full unmasked inputs, prompts, deduplicated payloads, milestone screen keyframes, and terminal output streams locally by default (`0700`/`0600` permissions), while redacting secrets and masked inputs fail-closed *before* bytes enter the writer channel.
- **Pure-Rust, Daemon-Free Footprint:** Introduce zero C/C++ native build dependencies, bind zero background daemon ports (preserving ADR-0001 and ADR-0007), and preserve `unsafe_code = "forbid"` across workspace crates.
- **Complete `v0.9.5` Diagnostic Loop:** Include file-follow `tail`, Chrome Trace / Perfetto JSON export, `asciicast v3` stream output, and `to-fixture` regression compilation in `v0.9.5`; defer standalone MCP servers, embedded SQLite/DuckDB engines, live IPC sockets, and remote telemetry push exporters to the post-`v0.9.5` extraction track (`#785`).
- **Backward Compatibility:** Keep existing `--record <PATH>` single-file Frame Log v3 behavior and all 33 contract replay fixtures unchanged.

## Requirements

**Core Portable Bundle & Storage Lifecycle**

- `R1.` The core flight-bundle writer, ring-retention manager, content-addressed blob store, and progressive-disclosure reader must live in a dedicated workspace crate with zero dependencies on Talaria domain, protocol, or TUI crates, verified by an automated dependency-layering test.
- `R2.` Every Talaria invocation (`talaria`, `attach`, `-p`, `--bg`, and CLI subcommands including `doctor`, `fleet`, `profiles`, `capabilities`, `configure`, `workflow`, `remote`, and `acp`) must record a Flight Bundle by default unless disabled via `--no-flight` or configuration (`flight.mode = "off"`). If `~/.talaria/flights/` is unwritable or hits `ENOSPC` / disk I/O errors, Talaria must degrade gracefully (continue running the session, surface one clear local warning notice, and never write unredacted bytes) rather than refusing to launch or crashing.
- `R3.` Each Flight Bundle must organize data for progressive agent disclosure across three tiers: a compact manifest (~300 tokens summarizing invocation metadata, git/version state, terminal capabilities, parent/seat correlation IDs, exit/trigger status, and first-error pointer), an ordered causal event stream aligned with OpenTelemetry `LogRecord` Events, and on-demand content-addressed blobs plus modality snapshots.
- `R4.` Large payloads (tool outputs, REST bodies, subprocess streams, and screen keyframes) must be deduplicated by SHA-256 digest in the bundle's blob store rather than repeated inline in the event stream.
- `R5.` Flight directories and files must be created with owner-only permissions (`0700` directories, `0600` files) and managed by a configurable size- and age-bounded ring policy that evicts oldest unpinned clean flights first while never deleting flights actively held open by concurrent Talaria processes.
- `R6.` Flights must automatically transition to `pinned` status on non-zero exit codes, panics, unexpected WebSocket disconnects, JSON-RPC parse errors, recorder channel drops, or child-process crashes, subject to a separate configurable pinned-storage ceiling that surfaces a clear notice when reached.
- `R7.` Terminal panic and signal teardown must restore raw mode and alternate-screen state first, then append a structured crash/signal record and flush pending buffered flight events within a bounded `<= 250 ms` deadline before process termination.

**Fail-Closed Security, Redaction, & Privacy Controls**

- `R8.` All credentials, bearer tokens, gateway tickets, API keys, passwords, sensitive headers, and non-loopback URL path/query secrets (`#612`) must be scrubbed prior to disk serialization using structural compile-time redaction policies alongside transport-level deny-sets; no CLI flag or environment variable may disable secret redaction.
- `R9.` Whenever terminal focus resides on a masked or secret-entry surface (`secret`, `sudo`, credential setup, or hidden pre-UI prompts), raw character keystrokes, pastes, and rendered secret characters must never be recorded; only event kind and post-edit character length (`masked_char`, `len_after`) may enter the stream.
- `R10.` Typing a leading space in the interactive composer must immediately mark the active draft `incognito` before subsequent characters are typed, suppressing raw character, paste, and composer-region screen-keyframe capture for that draft until submitted or cleared (matching submitted prompt-history incognito semantics).
- `R11.` Configuration must support `flight.mode = "full" | "metadata" | "off"`, and `talaria flight bundle --scrub-content` must produce a shareable diagnostic archive that retains causal structure, timings, layout geometry, and error metadata while stripping user prompt prose, assistant text, and workspace file contents.

**Runtime Capture Seams (Input, Loop, Screen, Wire, & Subprocesses)**

- `R12.` Interactive runs must record decoded terminal input events (keys, modifiers, press/repeat/release kinds, mouse hits, resize dimensions, and paste byte counts/redacted text) together with keymap resolution outcomes (active overlay, matched action, chord hold state, or swallowed/unbound status).
- `R13.` The single-channel application loop must emit monotonic causal envelopes (`seq`, `ts_ms`, `cause_seq`, semantic event name, compact state-transition summary, spawned effect descriptors, and local UI notices/warnings/errors), coalescing high-frequency streaming deltas into bounded span summaries while preserving exact ordering around interleaved inputs or errors.
- `R14.` Interactive runs must capture compressed Ratatui screen keyframes (plain text plus style/layout metadata, convertible to static SVG) on milestone transitions—startup placement, submission, overlay open/close, terminal resize, notice/error arrival, `/mark`, and turn settle—plus an in-process `asciicast v3` output stream (`"o"`, `"r"`, `"m"`, `"x"`) without wrapping an outer PTY or breaking the zero-frame idle TUI budget.
- `R15.` Wire and process capture must record foreground WebSocket frames, auxiliary WebSockets (`side_connection`, `fleet`, `peek`), `RestClient` HTTP requests/responses (with route-aware header/body redaction), ACP stdio exchanges, and local child-process lifecycles (`!` shell, `status_command`, `git`, external editor, voice helpers) tagged by connection/process ID and role, capping captured child stdout/stderr per stream (`<= 256 KiB` with `{truncated: true, total_bytes}` metadata).
- `R16.` Passing `--record <PATH>` must preserve its existing single-file Frame Log v3 behavior without disabling the default Flight Bundle (unless `--no-flight` is also specified).
- `R17.` Parent/child `flight_id` (via non-credential `TALARIA_PARENT_FLIGHT_ID`) and external terminal-seat metadata (when present) must propagate across `--bg` launches and detached `talaria-workflow` run journals so multi-process runs link back to their originating session without introducing environment-variable credentials.
- `R18.` Operators must be able to invoke `/mark [note]` (and a bindable shortcut) during interactive sessions to insert a timestamped bookmark marker into both `events.jsonl` and the `asciicast v3` stream, capture an immediate screen keyframe, and pin the active flight against automatic ring eviction.

**Agent Diagnostic CLI, Export, & Regression Fixture Promotion**

- `R19.` `talaria flight` must provide read-only `ls`, `summary`, `causal`, `slice`, `bundle`, `tail`, `export`, `to-fixture`, `status`, and `purge` subcommands supporting human-readable Markdown/text and deterministic `--json` output contracts, tolerating crash-truncated trailing lines on interrupted flights (`truncated_tail: true`) rather than failing whole-bundle reads.
- `R20.` `talaria flight causal` and `slice` must trace backward and forward across `cause_seq`, `SpanTrace`, and transport request IDs around errors (`--around-error`), bookmarks (`--at-mark`), or turn/time windows while strictly honoring `--max-tokens` budgets via progressive summary truncation.
- `R21.` `talaria flight tail` must follow a live flight's append-only files directly from disk without binding any network or Unix socket, and `talaria flight export --perfetto` must emit valid Chrome Trace / Perfetto JSON slices and flow events inspectable in standard trace viewers.
- `R22.` `talaria flight to-fixture <flight_id>` must distill a selected flight or time window into a sanitized, deterministic regression test artifact combining wire replay fixtures, scripted input/resize steps, and terminal screen assertions compatible with Talaria's in-process and PTY test suites.
- `R23.` Post-`v0.9.5` follow-up issue `#785` tracks extracting the proven `flight-recorder` crate, standalone SQL/MCP query server, and cross-runtime adapters for broader multi-application adoption once `v0.9.5` dogfooding stabilizes.

## Key Flows

- `F1.` **Daily-Driver Silent Capture & Post-Hoc Agent Diagnosis:** An operator hits a clipped overlay or swallowed shortcut during normal `talaria` use without `--record`, optionally types `/mark overlay stuck`, and later asks an AI coding agent to debug it; the agent runs `talaria flight ls --json`, reads `talaria flight causal --last --at-mark --max-tokens 6000`, inspects the attached before/after screen keyframes and reducer transition, and pinpoints the root cause in two commands.
- `F2.` **Crash / Panic Recovery:** An unexpected panic occurs while raw mode and an alternate-screen overlay are active; the panic hook restores terminal state cleanly, appends `panic` details + `SpanTrace`, flushes the flight channel within `<= 250 ms`, auto-pins the flight, and prints a one-line recovery path (`talaria flight summary <flight_id>`).
- `F3.` **Multi-Transport Defect Reconstruction:** A `/config` or model-role change fails silently due to a `RestClient` HTTP 4xx response followed by an expired status notice; `talaria flight causal --around-error` links the `UserAction` -> `AppEffect` -> redacted HTTP request/response -> local notice lifecycle in one timeline.
- `F4.` **One-Command Regression Promotion:** After diagnosing a bug in `<flight_id>`, an engineer or agent runs `talaria flight to-fixture <flight_id> --around-mark`, producing a scrubbed replay fixture and terminal screen snapshot assertion ready to commit into the test suite.

## Acceptance Examples

- `AE1.` **Masked Credential Input:** When the user enters a 24-character API key in `/configure` or answers a `secret.respond` / `sudo.respond` prompt, `events.jsonl`, `blobs/`, `snapshots/`, and the `.cast` stream contain zero characters of the secret; input events show `masked_char` steps up to `len_after: 24`.
- `AE2.` **Leading-Space Incognito Draft:** When the user types `" secret-thought"` starting with a space in the empty composer, keystroke capture switches to incognito on the leading space so none of `"secret-thought"` appears in keystroke events, composer screen keyframes, or prompt blobs.
- `AE3.` **Concurrent Multi-Seat Ring Eviction:** While Process A is mid-session in a 2-hour interactive TUI run and Process B finishes a `talaria -p` run that triggers ring cleanup, Process B evicts only completed unpinned flights and never removes or truncates Process A's active flight directory.
- `AE4.` **Idle TUI Frame Budget Preservation:** Leaving an interactive `talaria` session idle for 60 seconds with Flight Recorder enabled draws zero extra terminal frames and writes zero idle polling screen snapshots.
- `AE5.` **Backward-Compatible `--record`:** Running `talaria --record ./frames.jsonl -p "ping"` writes the exact single-file Frame Log v3 output to `./frames.jsonl` while also recording the invocation's Flight Bundle under `~/.talaria/flights/` (unless `--no-flight` is passed).
- `AE6.` **Scrubbed External Bundle:** Running `talaria flight bundle <flight_id> --scrub-content` produces an archive verified free of user prompt strings, assistant prose, file contents, and credentials while preserving `AppMessage` kinds, overlay transitions, `(cols, rows)` geometry, HTTP status codes, and error stack/span metadata.
- `AE7.` **Unwritable / Disk-Full Flight Store:** When `~/.talaria/flights/` is read-only or disk space is exhausted (`ENOSPC`), `talaria` still launches and completes turns normally, displays one non-fatal flight-recorder warning notice, and writes zero partial unredacted secrets.

## Success Criteria

- An AI coding agent handed only `talaria flight` CLI access can reconstruct the exact input sequence, rendered terminal screen state, reducer transitions, wire/subprocess exchanges, and error cause for seeded defects across TUI input, REST dashboard calls, WebSocket drops, and panics in `<= 3` CLI invocations and `< 8,000` context tokens.
- Zero raw credentials, gateway tickets, masked prompt characters, or leading-space incognito drafts appear anywhere on disk across automated redaction property tests (`proptest`) and corpus scans.
- Interactive input-to-render P99 latency overhead remains `< 0.5 ms`, idle CPU/frame budget remains zero, and `cargo test --workspace` + workspace layering/lint gates (`unsafe_code = "forbid"`) pass with zero C/C++ build dependencies added to default release builds.

## Scope Boundaries

**In Scope (`v0.9.5`)**

- Portable, zero-Talaria-dependency Flight Bundle workspace crate (`manifest.json`, OTel-aligned `events.jsonl`, SHA-256 `blobs/`, milestone `snapshots/`, pure-Rust `.cast` stream, ring GC, auto-pinning, `<= 250 ms` panic/signal flush, graceful `ENOSPC` degradation).
- Fail-closed pre-write redaction across wire frames, HTTP routes/headers, URLs (`#612`), reducer projections, masked inputs, leading-space incognito drafts, and `--scrub-content` bundle export.
- Runtime taps across all CLI modes/subcommands, `TuiScreen::input`, `app::update` / `AppEffect`, `InlineTerminal` milestone keyframes + `.cast`, foreground/side/fleet/peek WebSockets, `RestClient` HTTP, ACP stdio, child processes (`<= 256 KiB` stream cap), workflow `flight_id` lineage, and `/mark`.
- `talaria flight` CLI (`ls`, `summary`, `causal`, `slice`, `bundle`, `tail`, `export --perfetto`, `to-fixture`, `status`, `purge`) with crash-truncated tail tolerance (`#782`).
- Tracked follow-up GitHub issue (`#785`) to extract the proven crate and cross-app tooling after `v0.9.5` dogfooding.

**Deferred Post-`v0.9.5` (`#785`)**

- Extracting the Flight Bundle crate into a shared multi-application repository with C#/FFI, desktop accessibility-tree, web, and simulation-engine snapshot adapters.
- Standalone `flight-mcp` server and embedded SQLite/DuckDB SQL query engine over flight archives.
- Live IPC/socket debug console streaming and remote OTLP, Sentry, or PostHog network exporters.

**Out of Scope**

- Outer PTY wrapper recording (`ttyrec` / `asciinema` CLI subprocess wrapping) or linking `GPL-3.0` code.
- Background telemetry collector daemons (`talariad`) that violate Talaria's standalone client boundary.
- Any flag or mode that disables secret/credential redaction on disk.

## Dependencies / Assumptions

- Stock Hermes gateways (`>= v0.23.0`) require no server-side changes; correlation relies on client-side `flight_id` envelopes alongside existing JSON-RPC `request_id` and Hermes `session_id` / `admission_id` fields.
- Issue `#612` (non-loopback URL bearer-path redaction and `StatusCommandService` stop signal) sits in `Talaria v0.9.5` alongside `#783` (capture engine & runtime seams), `#782` (`talaria flight` CLI, gated on `#783`'s `crates/flight-recorder` contract), and `#784` (`Release Talaria v0.9.5`), while `#785` tracks post-`v0.9.5` standalone extraction.
- Any newly added pure-Rust workspace crates (such as `secrecy`, `tracing-error`, `flate2`, or `redactable`, plus `insta` / `termlens` in `dev-dependencies`) must pass license (`MIT` / `Apache-2.0`), MSRV (`1.98.1`), and zero-C-toolchain checks during planning.

## Outstanding Questions

### Resolve before planning

- None; the `v0.9.5` scope boundary is confirmed.

### Deferred to planning

- Exact crate selection vs. minimal internal trait for structural compile-time redaction (`redactable` proc-macro compile-time benchmark vs. lightweight internal `Redact` trait + `secrecy`).
- Exact default numeric ring budgets (`512 MiB` / `14 days` unpinned and `1 GiB` pinned ceiling vs. tighter defaults) and compression framing (`flate2` gzip vs. uncompressed JSONL + `.cast.gz`).
- Exact `avt` vs. existing `vt100` (`=0.16.2` / `0.18.1`) choice for `.cast` replay verification in `to-fixture` tests.

## Sources / Research

- Ideation artifact: `docs/ideation/2026-11-28-flight-recorder-observability-ideation.md`
- Existing Talaria contracts & ADRs: `AGENTS.md`, `docs/formats/frame-log.md`, `docs/formats/stream-v1.md`, `docs/engineering-journal/DECISIONS.md`, `crates/hermes-client/src/record.rs`, `crates/hermes-client/src/redact.rs`, `crates/talaria-tui/src/terminal.rs`, `crates/talaria-workflow/src/journal/blobs.rs`
- External specifications & reference implementations: OpenTelemetry `LogRecord` Events (`1.63.0`), `asciicast v3` specification, Perfetto Trace Event Format, Ratatui snapshot testing recipes (`TestBackend`, `insta`, `termlens`), and `iced` Elm-architecture message/effect replay (`iced_test` / `comet`).
