# Should Talaria write clickable terminal links?

**Recommendation for [issue #908](https://github.com/infiquetra/talaria/issues/908) — do not build.**
Keep destinations visible and copyable. For changed files, prefer the proposed
[open in editor action](https://github.com/infiquetra/talaria/issues/869) (`review_open_file`)
on `/changes`. It can verify the file when the user presses `E`. A link in scrollback can point
at a different file by the time someone clicks it.

Operating System Command 8 (OSC 8) can attach a hidden destination to terminal cells.
The main benefit here would be opening a long URL across a line break. The tests below
show that even a working link can lose its target when the user scrolls back in tmux.
Supporting the live conversation would also require tracking links across redraws.
This study changes no terminal behavior.

## What survived a trip through scrollback?

On 2026-12-19, a standalone Linux probe outside Talaria wrote three test rows in a 60-column window.
It put `LINK` beside an unlinked `PLAIN`, then split a second label over `WRAP-A` and
`WRAP-B`. Each fragment opened and closed its own link with empty parameters and the
[standard string terminator](https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda).
The two targets were `https://example.invalid/one` and `https://example.invalid/two`.
Labels deliberately omitted the URL to distinguish explicit links from automatic detection.

On a virtual X display, the probe compared pixels over `LINK` before, during and after hover.
It clicked all four labels and recorded the URL handed to a local handler without opening
a browser. It selected the three rows, copied them, and pasted into a byte reader. It repeated
those checks after scrolling the rows off screen and returning to the top of history.
Multiplexer tests used kitty's mouse selection and clipboard, returning to the pane for paste.

| Terminal or path | Evidence | Link rendered on hover | Click reached the right target | Copy and paste | Settings or passthrough |
| --- | --- | --- | --- | --- | --- |
| [kitty](https://sw.kovidgoyal.net/kitty/conf/#opt-kitty.allow_hyperlinks) 0.32.2 | Tested | Yes | Yes, Control+Shift+click | Exact | Direct, `allow_hyperlinks yes`, local `open_url_with` |
| [WezTerm](https://wezterm.org/hyperlinks.html#explicit-hyperlinks) 20240203-110809-5046fc22 | Tested | Yes | Yes, click | Exact | Direct, local `open-uri` handler |
| [tmux 3.4](https://github.com/tmux/tmux/blob/3.4/tmux.1#L3871-L3872) in kitty | Tested | No | No | Exact | Empty configuration, `xterm-kitty`, `allow-passthrough off` |
| tmux 3.4 in kitty with `hyperlinks` | Tested | Pane only | Pane only, lost in copy mode | Exact | Added `xterm-kitty:hyperlinks` to `terminal-features`, status bar and passthrough off |
| [Zellij](https://github.com/zellij-org/zellij/blob/v0.46.1/zellij-utils/assets/config/default.kdl#L560-L566) 0.46.1 in kitty | Tested | Yes | Yes | Padded | One frameless pane, mouse mode off, default `osc8_hyperlinks`, no wrapper |
| Zellij 0.46.1 in kitty with links disabled | Tested | No | No | Padded | Same setup with `osc8_hyperlinks false` |
| Herdr (`herdr-app`) | Partial, core 0.1.23 only | Window unverified | Unverified | Window unverified | `hc read` returned the expected text without escapes. Window passthrough unknown |
| [iTerm2](https://iterm2.com/feature-reporting/Hyperlinks_in_Terminal_Emulators.html) | Documented since 3.1 | Supports links, hover unverified | Documented | Unverified | Direct, no multiplexer |
| [Ghostty](https://ghostty.org/docs/config/reference#link-osc8) | Documented | Highlight supported | Supported | Unverified | Direct, `link-osc8` must be enabled |
| [Terminal.app](https://support.apple.com/guide/terminal/keyboard-shortcuts-trmlshtcts/mac) | Unverified for OSC 8 | Unknown | Unknown. Apple documents Command+double-click on visible URLs | Unverified | Direct, no verified OSC 8 setting |

Positive click results include both fragments. The plain control never opened.
“Exact” means `LINK PLAIN`, `WRAP-A`, `WRAP-B` joined by line feeds, excluding the expected
bracketed paste delimiters. “Padded” adds trailing spaces up to column 60 on the first two
rows even with links disabled. Neither result contained hyperlink escapes or hidden targets.
This tested explicit row breaks. Native soft wrapping, resizing, nested multiplexers, macOS
and later tmux versions remain unverified. A screen read cannot establish window behavior.

## How a scrollback implementation would work

Source references use [the studied revision](https://github.com/infiquetra/talaria/tree/4e66595662061ff87fc87fe6fc592f65f326b5cf).
Short source paths below start in `crates/talaria-tui/src/`.

1. **Keep the domain pure.** The assistant already supplies text
   (`crates/talaria-core/src/session/cell.rs:251-257`). No new core fields or dependencies.
   Keep [architecture decision record 0002 (ADR-0002)](../../platform-specs/04-architecture/adrs/0002-the-domain-core-is-framework-independent.md)
   and the transitive ban on terminal libraries (`crates/talaria-core/tests/layering.rs:383-401`).
2. **Carry the target with its text.** In `talaria-tui`, validate the parsed Markdown
   `Tag::Link` destination before flattening it. Add an optional shared, immutable
   `Arc<ValidatedTarget>` to `Piece` and borrow it in each grapheme `Unit`. Emit a proposed
   `HistorySpan { span, target }` inside a `HistoryLine` retaining line style and alignment.
   Merge only equal styles within the **same link occurrence** or between unlinked spans.
   A side table keyed by input offsets or
   span indices would drift as the renderer collapses spaces, merges styles and inserts
   prefixes (`markdown/render.rs:364-382,453-478`, `markdown/wrap.rs:7-48,62-80,122-143`,
   `history.rs:135-175`). Keep prefixes, padding and separators unlinked.
3. **Preserve metadata through both wraps.** Give `CellLines` a commit-only method
   with an unlinked default. Forward it through `FoldedCells`, `CapturedCells` and
   `ThemedCells`, including continuations. Carry owned history rows in `ZonedLines` for
   both closed blocks and final cells. Keep ordinary `Line` inputs to `commit_lines`
   unlinked. Project the same visible text without targets for the pager, workspace,
   live tail and flight recording. This costs an optional target handle per span, one
   owned destination per link and changes in both the terminal and command-line crates
   (`history.rs:14-45`, `tool_cell.rs:2119-2131`, `theme/cells.rs:127-153`,
   `reply_commit.rs:118-151,238-260`, `crates/talaria-cli/src/run.rs:1300-1345,2384-2404,7987-8013,8255-8285`).
4. **Keep the final safety check.** Sanitize every span in `commit_zoned`. Drop the
   entire link if cleaning, truncation or layout changes any destination text. Queue
   sanitized rows with their metadata. Split both the fast single-byte path and the
   grapheme path in `wrap_lines` at the actual output width. Each fragment inherits
   the same validated target. Before writing any fragment, verify that joining all of
   that link's fragments yields the exact target. Include the queue after resize and
   the short-screen exit path
   (`history.rs:489-565`, `terminal.rs:1490-1514,1554-1614,2533-2551`).
5. **Only `terminal.rs` writes escapes.** In `Batch::styled_row`, append a fixed OSC 8
   opener, the validated destination and a string terminator, then the styled fragment.
   Close with the empty destination before a newline, cursor move, turn marker or any
   unrelated text. Never accept link parameters from content. Track partial writes so
   recovery, release and panic restoration can terminate an unfinished sequence and
   close any open link before further output. A style reset alone cannot do that
   (`terminal.rs:993-1038,1126-1146,1195-1207,2268-2292,2584-2603`,
   `crates/talaria-tui/tests/escape_custody.rs:51-72,98-106`).

[Native scrollback (ADR-0009)](../../platform-specs/04-architecture/adrs/0009-finished-output-lives-in-native-scrollback.md)
commits finished output once. Its [workspace amendment (ADR-0013)](../../platform-specs/04-architecture/adrs/0013-optional-layout-uses-a-full-screen-workspace.md)
defers that write until inline mode returns. Keep the live region plain. Ratatui 0.30.2
uses [spans](https://docs.rs/ratatui-core/0.1.2/ratatui_core/text/struct.Span.html)
with content and style. Its [buffer cells](https://docs.rs/ratatui-core/0.1.2/ratatui_core/buffer/struct.Cell.html)
have no target. An unchanged label with a changed destination would escape the frame
comparison. Correct live links would need previous and current per-cell targets, invalidation
on moves and erasure, and changes to both diff and repaint writers
(`Cargo.lock:2461-2462,2478-2479`, `terminal.rs:1852-1864,2087,2422-2479`).

## What could qualify as a link?

**Default to text.** If reconsidered, require explicit opt-in and a tested terminal,
version and multiplexer combination. No startup query, passthrough wrapper or automatic
configuration changes. Treat ambiguous or nested paths as unsupported. The existing
feature check covers `TERM`, `TMUX` and `STY` for other markers. Include Herdr and Zellij
explicitly and never infer a direct connection solely from a terminal name
(`crates/talaria-cli/src/run.rs:8879-8889`, `terminal.rs:161-188`). Suppress OSC 8 for
nonempty `NO_COLOR`, colorless or plain profiles, `TERM=dumb`, redirected output, print
mode, recordings and replay. Preserve the readable text in every case
(`theme/detect.rs:163-178`, `theme/mod.rs:206`, `crates/talaria-cli/src/run.rs:8682-8684`).

**Allow only explicit, visible web destinations.** For a future implementation the
uniform resource identifier (URI) allowlist would contain only `https` and `http`.
Use the existing `url::Url` parser (`crates/talaria-tui/Cargo.toml:23`). Apply these
conservative rules to assistant Markdown links, never to arbitrary tool output, raw
markup, code, images, or text that merely looks like an address.

- Before parsing the candidate URL, reject bytes outside `0x21` through `0x7e`, backslashes
  and percent escapes. This excludes whitespace, controls, invisible and bidirectional
  formatting, and ambiguous encodings. Reject relative URLs, missing hosts, credentials
  and encoded internationalized host labels (`xn--`). Require an absolute, canonical
  serialization identical to the candidate. Reject anything changed by sanitization.
  Proposed limits are 2,048 bytes per target and 128 linked fragments per commit.
  If a link would exceed either limit, leave it entirely as readable text.
  [URL rendering risks](https://url.spec.whatwg.org/#url-rendering) include misleading
  usernames and visually confusable hostnames.
- Only the complete, exact destination may carry a link. For
  `[guide](https://example.invalid/manual)`, show `guide (https://example.invalid/manual)`
  with just the URL active. Never hide the scheme, host, port, path, query or fragment
  behind a label, hover preview, clipping or ellipsis. Give the destination a readable
  style independent of label formatting. If the destination cannot be shown in full
  in one commit, leave the whole link inert. Keep the existing visible
  destination rule for differing labels (`markdown/render.rs:364-382,434-450`).
- Preserve the existing neutralization before Markdown parsing and after rendering.
  Raw OSC bytes in model, gateway or tool strings remain visible stand-ins. Never
  interpret them as link metadata (`markdown/mod.rs:249-259`, `markdown/sanitize.rs:5-32`,
  `crates/talaria-core/src/text.rs:6-29,144-147`,
  `crates/talaria-tui/tests/integration/profiles_render.rs:770-782`). A terminal may
  independently recognize plain URLs. Talaria cannot control that or later redirects.

## Why file links stay off

**Never emit `file://` for a remote session.** Check the application's actual
`HostTarget` at launch and after every `/hosts` change, including a saved default,
`--remote` and `UnboundRemote`. Reject unknown origins before any local file lookup.
Bind any proposed local candidate to its originating host generation and session.
Discard stale metadata on switches and recheck queued rows before writing. A matching
local pathname proves nothing about a remote file (`crates/talaria-app/src/connection.rs:155-165,197-207`,
`crates/talaria-app/src/app.rs:2109-2124,11637-11647,24141-24157`).

Even locally, never convert a model-supplied file URI or a compact receipt into a link.
`ToolView.subject` can be shortened or made relative to the session folder
(`crates/talaria-core/src/session/tool_view.rs:16-20,174-183,614-630,785-796`).
A separate local design would require proof that terminal and checkout share a machine.
The application would resolve the original path against a trusted checkout off the
render thread, canonicalize both, and reject missing files, traversal and symlink escapes
(`crates/talaria-app/src/review/locate.rs:95-112`).

For a verified same-machine file, [the file URI standard](https://www.rfc-editor.org/rfc/rfc8089.html#section-2)
allows an empty authority and absolute path. Percent-encode the bytes of each path
segment once using the 8-bit Unicode transformation format (UTF-8). Preserve slashes
and escape spaces, `#` and `%` as `%20`, `%23` and `%25`.
Both Linux handlers received `file:///example/A%20B%23C.txt` unchanged. With
`file://localhost/example/A%20B%23C.txt`, kitty removed `localhost` and WezTerm retained it.
These tests stopped at handler dispatch. They establish neither file opening nor macOS
compatibility. The [terminal hyperlink convention](https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda#file-uris-and-the-hostname)
recommends a matching hostname. Publishing hostnames and full paths in scrollback carries
a privacy cost, and Talaria cannot revalidate a later click. Keep local files plain too.

Revisit **scrollback only** if users need wrapped web links despite the visible fallback.
First repeat the probe in the unverified windows, then require byte-level tests for
adjacent equal styles with different targets, wide characters, resizing, partial writes,
queued host switches and all suppression paths. Keep the layering and escape custody tests
unchanged. No implementation card is recommended now.
