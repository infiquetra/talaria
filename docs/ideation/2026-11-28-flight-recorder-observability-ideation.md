---
date: 2026-11-28
topic: flight-recorder-observability
focus: End-to-end session recording across commands, terminal input, screen state, wire traffic, and errors for AI-agent debugging in v0.9.5
scope: broad
repo: talaria
maturity: idea-ready
---

# Ideation: Flight Recorder and End-to-End Session Observability

## Grounding Context

**Repo:** `talaria` (`v0.9.4`, 7 Rust workspace crates: `hermes-contract`, `hermes-client`, `talaria-core`, `talaria-app`, `talaria-tui`, `talaria-workflow`, `talaria-cli`) enforces `unsafe_code = "forbid"`, a standalone non-daemon client boundary (ADR-0001, ADR-0007), a single-channel pure update loop (`ScreenInput` -> `AppMessage` -> `app::update` -> `AppEffect`, ADR-0002), a strict terminal escape-sequence boundary in `crates/talaria-tui/src/terminal.rs` (ADR-0009, ADR-0010, ADR-0013) with a zero-frame idle budget, and pre-write secret redaction (`crates/hermes-client/src/redact.rs`). Today, `crates/hermes-client/src/record.rs` records only the single foreground WebSocket when `--record <PATH>` is explicitly passed; `RestClient` HTTP dashboard calls, auxiliary WebSockets (`side_connection`, `fleet`, `peek`), ACP stdio, subprocesses, keystrokes/chords, rendered screen buffers, expired local notices, and panic context are unrecorded.

**Ecosystem & Research Inputs:** Evaluated permissive (`MIT` / `Apache-2.0`) Rust crates and open specifications across TUI testing/recording (`ratatui::backend::TestBackend`, `insta`, `termlens`, `avt`, `vt100`, `asciicast v3` `.cast.zst` open spec—excluding the `GPL-3.0` `asciinema` CLI), flight-recorder tracing (`tracing-error`, `tracing-appender`, custom ring `Layer` since `ringlog` `0.8.1` was yanked in March 2026), compile-time redaction (`secrecy`, `redactable`), Elm-architecture message/effect replay (`iced_test` / `comet`), and cross-runtime telemetry formats (flattened OpenTelemetry `LogRecord` Events, OTel GenAI semantic conventions, Perfetto/Chrome Trace JSON, and SHA-256 content-addressed blob stores avoiding OpenAI `codex-rs#42345`'s 1.44 GB inline JSONL bloat and `atuin#4453`'s outer-PTY protocol breakage).

## Topic Axes

- Always-On Flight Recorder & Storage Lifecycle
- Pure-Loop Causal Spine & Error Ledger
- Input, Keymap, & Screen-Truth Telemetry
- Multi-Transport & Subprocess Wire Capture
- Agent Diagnostic Packaging, Query, & Fixture Promotion

## Ranked Survivors

### 1. Always-On Redacted Flight Recorder Ring (`~/.talaria/flights/`)

Record every Talaria invocation by default into a size- and age-bounded local `0700`/`0600` flight ring with panic and signal flushing, built on a zero-Talaria-dependency `crates/flight-recorder` workspace crate.

Every CLI entry point (`talaria`, `attach`, `-p`, `--bg`, and subcommands) allocates a monotonic `flight_id` bundle directory (`manifest.json`, `events.jsonl`, content-addressed `blobs/`, and modality `snapshots/`) via non-blocking off-loop writers while enforcing a configurable disk/age cap that evicts unpinned clean flights first. The terminal panic hook in `crates/talaria-tui/src/terminal.rs` restores terminal modes first, then writes a structured panic record and flushes the bounded in-memory ring before exiting.

Turning recording from opt-in `--record` ceremony into an always-on black box captures intermittent daily-driver defects the first time they happen, while isolating the bundle writer in `crates/flight-recorder` allows extracting the crate for sibling Rust, desktop, and engine applications after `v0.9.5` dogfooding. Pre-write redaction (`redact.rs`, `secrecy`, `redactable`) and content-addressed blob deduplication keep disk churn small and public-safe.

| field | value |
|---|---|
| basis | `direct:` `crates/talaria-cli/src/args.rs:51`, `crates/hermes-client/src/record.rs:118`, `crates/talaria-tui/src/terminal.rs:555`, and user seed |
| source | `combined` |
| confidence | 94 |
| complexity | Med |
| axis | Always-On Flight Recorder & Storage Lifecycle |
| status | Explored |

### 2. Pure-Loop Causal Spine (`ScreenInput -> AppMessage -> AppEffect` Envelope Tap)

Tap Talaria's single application event channel to emit monotonic causal envelopes linking inputs, reducer state transitions, local UI notices, and spawned `AppEffect` outcomes without per-frame state cloning.

Instrument `TuiScreen::input` (`crates/talaria-cli/src/run.rs`) and `app::update` (`crates/talaria-app/src/app.rs`) following the Elm/TEA message-and-effect replay pattern (`iced_test` / `tracing-error` `SpanTrace`) so each step logs `{seq, ts_ms, cause_seq, event_name, attrs, effects, notices, errors}` into `events.jsonl` aligned with OpenTelemetry `LogRecord` Events. High-frequency streaming text/thinking deltas coalesce into bounded span summaries while large payloads store SHA-256 references in `blobs/`.

Because `AGENTS.md` rule 6 routes every state change through one channel, tapping this single seam captures 100% of application logic transitions—including local-only warnings and unacknowledged submission notices that never cross the wire. Streaming-delta coalescing must preserve exact sequence ordering whenever concurrent user input or transport errors interleave mid-turn.

| field | value |
|---|---|
| basis | `direct:` `AGENTS.md` rule 6, `crates/talaria-cli/src/run.rs:146-194`, `crates/talaria-app/src/app.rs:235-434`, and `docs/engineering-journal/QUEUED.md` |
| source | `combined` |
| confidence | 92 |
| complexity | Med |
| axis | Pure-Loop Causal Spine & Error Ledger |
| status | Explored |

### 3. Agent-First Flight Slicer & Causal Bundle CLI (`talaria flight`)

Provide read-only `talaria flight` subcommands that distill multi-stream Flight Bundles into token-budgeted causal slices, Perfetto/OTel exports, and self-contained incident reports for AI coding agents.

Ship `talaria flight ls`, `summary`, `causal`, `slice`, and `bundle` with `--json` and Markdown output modes (`--last`, `--around-error`, `--at-mark`, `--max-tokens`). Agents read Tier 0 `manifest.json` (~300 tokens) first, inspect backward causal chains in Tier 1 `events.jsonl`, and pull Tier 2 `snapshots/` or `blobs/` on demand—cutting diagnostic token usage by 80-95% compared to raw JSONL dumps.

Without progressive disclosure, a 45-minute coding session overwhelms an AI agent's context window with repetitive deltas. Projecting stable semantic event names rather than raw Rust `Debug` output keeps agent tooling resilient across internal refactors.

| field | value |
|---|---|
| basis | `direct:` user seed, `docs/formats/stream-v1.md`, and `docs/engineering-journal/DECISIONS.md` (2026-11-11 dogfooding) |
| source | `combined` |
| confidence | 91 |
| complexity | Low |
| axis | Agent Diagnostic Packaging, Query, & Fixture Promotion |
| status | Explored |

### 4. Unified Multi-Socket, REST Dashboard, & Subprocess Wire Tap

Extend wire capture beyond the single foreground WebSocket to cover `RestClient` HTTP exchanges, auxiliary WebSockets (`side_connection`, `fleet`, `peek`), ACP stdio, and child processes under pre-write redaction.

Route all transport and subprocess lifecycles (`!` shell commands, `status_command`, `git`, external editor, voice helpers) through a shared flight sink tagged by `conn_id` and `role`, extending `crates/hermes-client/src/redact.rs` with HTTP header/route rules and non-loopback URL path secret scrubbing (`#612`). Keep existing `fixtures/frames/*.jsonl` Frame Log v3 untouched for single-socket `ReplayTransport` contract tests while writing multi-transport records into the flight bundle.

Configuration, model-role, `/resume`, `/fleet`, cron, and status-command defects routinely span REST or child-process boundaries that Frame Log v3 omits (`docs/formats/frame-log.md:158`). Subprocess stdout/stderr capture must enforce strict byte caps and secret scrubbing so large git diffs or shell outputs do not bloat bundles.

| field | value |
|---|---|
| basis | `direct:` `docs/formats/frame-log.md:158`, `crates/hermes-client/src/rest.rs`, `docs/engineering-journal/DECISIONS.md` (2026-10-23), and `#612` |
| source | `frame-agent` |
| confidence | 90 |
| complexity | Med |
| axis | Multi-Transport & Subprocess Wire Capture |
| status | Explored |

### 5. Privacy-Preserving Keystroke, Keymap, & Screen-Keyframe Stream (`.cast.zst` + Buffer Snapshots)

Capture terminal inputs, keymap resolution across all overlays, milestone Ratatui screen keyframes, and optional redacted `asciicast v3` (`.cast.zst`) output in-process without wrapping the outer PTY.

Log decoded terminal events (`key`, modifiers, `Release`/`Repeat`, paste length/redacted content, mouse hits, `(cols, rows)` resizes) plus keymap dispatch (`active_overlay`, resolved `UserAction` or swallowed/unbound key), converting masked-input keys (`secret`, `sudo`, API key prompts) into length-only `{kind: "masked_char", len_after}` records before buffering. On milestone transitions (submit, overlay open/close, resize, notice/error, `/mark`, turn settle), store compressed Ratatui `Buffer` text/SVG keyframes in `snapshots/` alongside an in-process `.cast.zst` output stream (`"o"`, `"r"`, `"m"`, `"x"`) inspectable via `avt` or `vt100`.

In-process capture avoids the shell-integration and pixel-geometry bugs of outer PTY wrappers (`atuin#4453`, `atuin#4615`) and respects Talaria's zero-idle-frame budget while proving exactly what appeared on screen during layout or focus bugs. Care is required to pause or mask `.cast.zst` output if any unmasked credential surface ever renders inline.

| field | value |
|---|---|
| basis | `direct:` `crates/talaria-tui/src/terminal.rs:640-780`, `crates/hermes-client/src/redact.rs`, `external:` `asciicast v3` open spec & `avt` (`Apache-2.0`), and user seed |
| source | `combined` |
| confidence | 88 |
| complexity | Med |
| axis | Input, Keymap, & Screen-Truth Telemetry |
| status | Explored |

### 6. Instant `/mark` Anomaly Bookmark & Auto-Pinning Trigger Rules

Let operators bookmark live UI or behavioral anomalies via `/mark [note]` or a key chord while automatically pinning flights on errors, unexpected disconnects, dropped frames, or panics.

Executing `/mark [note]` appends a `Bookmark` event to `events.jsonl` (and an `"m"` marker to `.cast.zst`), captures an immediate Ratatui screen keyframe, and sets `pinned: true` in `manifest.json` so ring rotation never evicts the flight. Automatic pinning triggers on non-zero exits, panics, JSON-RPC `parseError`, recorder channel overflow (`kind: "dropped"`), unexpected WebSocket drops, and subprocess crashes.

An explicit `t_ms` bookmark turns an hour-long interactive session into a surgical `--at-mark` query window for an AI debugging agent with near-zero UI surface area. Auto-pinning must enforce a separate pinned-storage ceiling or warning so repeated crash loops cannot exhaust disk space unboundedly.

| field | value |
|---|---|
| basis | `external:` aviation FDR event markers & `asciicast v3` `"m"` marker spec, grounded in `crates/hermes-client/src/record.rs` |
| source | `frame-agent` |
| confidence | 86 |
| complexity | Low |
| axis | Always-On Flight Recorder & Storage Lifecycle |
| status | Explored |

### 7. Cross-Boundary Trace Stitching & Regression Fixture Compiler (`talaria flight to-fixture`)

Propagate `flight_id` across CLI invocations, detached `talaria-workflow` run journals, and terminal seat environments, and compile recorded bug windows into deterministic `TestBackend` / `termlens` regression tests.

Record parent/child `flight_id` lineage inside `manifest.json` and `crates/talaria-workflow/src/journal/record.rs` (`RunStarted`), and add `talaria flight to-fixture <flight_id>` extending `tools/record-fixture` to emit sanitized Frame Log v3 fixtures plus scripted input/resize steps and `insta` / `termlens` screen assertions.

Turning any dogfooded failure into a deterministic regression test compounds reliability before `v1.0.0` (`#616`, `#617`). Multi-transport bugs spanning both WebSocket and REST calls require pairing `ReplayTransport` with optional canned REST fixtures.

| field | value |
|---|---|
| basis | `direct:` `crates/talaria-workflow/src/journal/record.rs`, `tools/record-fixture`, `#616`, and `external:` `termlens` (`MIT/Apache-2.0`) |
| source | `frame-agent` |
| confidence | 84 |
| complexity | Med |
| axis | Agent Diagnostic Packaging, Query, & Fixture Promotion |
| status | Explored |

## Did not survive (revivable)

| id | title | summary | reason | status |
|---|---|---|---|---|
| R1 | Raw PTY `ttyrec` / `asciinema` stdin+stdout wrapper | Wrap `talaria` in an outer PTY proxy teeing raw stdin and stdout bytes. | Breaks pre-write secret redaction on raw stdin and corrupts terminal/multiplexer queries (`atuin#4453`). | rejected |
| R2 | Resident `talariad` local collector daemon | Run a persistent background daemon ingesting telemetry over localhost sockets. | Contradicts ADR-0001 / ADR-0007 standalone-client invariant when per-flight files + offline CLI query work lock-free. | rejected |
| R3 | Full `AppState` JSON clone on every `AppMessage` | Serialize full `talaria_core::AppState` after every reducer update. | Streaming token deltas fire dozens of updates/sec, causing severe CPU and multi-hundred-MB log bloat vs. causal envelopes (#2). | rejected |
| R4 | 60 Hz full Ratatui buffer dump on every `draw_live` | Snapshot the entire `cols x rows` cell grid on every streaming redraw. | Inferior duplicate of milestone screen keyframes + `.cast.zst` (#5) at 50x higher disk volume. | rejected |
| R5 | Mandatory OpenTelemetry Collector + Jaeger/Grafana stack | Require Dockerized tracing backends to view Talaria flight logs. | Poor ergonomics for AI coding agents compared to deterministic local `talaria flight` CLI slices (#3). | rejected |
| R6 | Unredacted `--record-raw` developer flag | Allow disabling `redact.rs` via CLI flag or env var during debugging. | Violates public-safe security posture and risks leaking live credentials into bug bundles or agent contexts. | rejected |
| R7 | Shared live SQLite/DuckDB writer inside TUI loop | Write events from all concurrent `talaria` processes into one `.db` file live. | Multi-process WAL lock contention and panic-time corruption risk vs. per-flight append-only files + query-time SQLite/DuckDB. | rejected |
| R8 | Live background LLM anomaly watcher sidecar | Spawn a secondary model live alongside every session to narrate issues. | Scope overrun and wasted token quota on clean sessions when post-hoc causal slicing (#3) is exact. | rejected |
| R9 | Overload Frame-Log v3 `.jsonl` schema in-place | Mix UI, HTTP, and reducer records directly into `docs/formats/frame-log.md` v3 files. | Risks breaking 33 `fixtures/frames/` contract tests and `ReplayTransport`; keep `wire` records clean inside Flight Bundle v1. | rejected |
| R10 | OS window PNG screenshot capture on error | Capture desktop window screenshots on TUI errors. | Fails over SSH/headless/Linux/multiplexers (`#615`), requires OS screen permissions, and is less accurate than Ratatui cell grids (#5). | rejected |
| R11 | Server-side Hermes gateway flight-recording patch | Modify Hermes gateway to record client UI state and REST calls. | Violates stock-Hermes compatibility (`>= v0.23.0`) and misses client-local keystrokes, keymaps, and rendering. | rejected |

## Co-ideation log

| source | entered | idea / seed | outcome |
|---|---|---|---|
| user-seed | Phase 0 | Record a unified stream of commands, screen input/state, and errors | Survived across #1, #2, #4, and #5 (outer PTY variant cut as R1) |
| user-seed | Phase 0 | Structure telemetry so AI agents can piece together and debug everything | Survived as #3 (`talaria flight` slicer/bundle) and #7 (`to-fixture`) |
| user-seed | Phase 0 | Build on existing Talaria recording primitives; target pre-1.0 (`v0.9.5`) with reusable `crates/flight-recorder` + post-`v0.9.5` extraction issue | Incorporated into #1-#7 scope and crate boundary |
