# talaria-demo

`talaria-demo` draws the screenshots in `docs/images/` from the recordings in
`fixtures/frames/`. It runs the real `talaria` binary in a pseudo-terminal against the local
gateway double, follows a short script for each scene, and writes what is on the screen as an
SVG picture and an asciicast.

Nothing is spent and nothing leaves the machine. The gateway double
(`crates/hermes-client/examples/mock_gated_gateway.rs`) listens on the loopback address and
plays back one recording. No Hermes gateway is contacted and no Hermes home is read.

## Running it

```sh
# Draw every scene again and write the files in docs/images.
cargo run --locked --manifest-path tools/demo/Cargo.toml

# Draw every scene, write nothing, and fail when a file in docs/images differs.
cargo run --locked --manifest-path tools/demo/Cargo.toml -- --check

# Draw one scene.
cargo run --locked --manifest-path tools/demo/Cargo.toml -- --scene approval

# Name each scene and its recording.
cargo run --locked --manifest-path tools/demo/Cargo.toml -- --list
```

The tool builds the release `talaria` binary and the gateway double before it draws, so a
picture never comes from a stale binary. `--talaria PATH` and `--gateway PATH` use binaries
that are already built and skip that build. `--help` lists every option.

After a change to what Talaria shows, run the tool without `--check`, look at the pictures,
and commit them with the change.

## Scenes

A scene is one file in `tools/demo/scenes/`. The file name is the name of the pictures.

| Scene | Recording | Shows |
| --- | --- | --- |
| `answer-and-diff` | `tool-diff.jsonl` | An answer that reads a file, edits it, and shows the diff |
| `approval` | `approval.jsonl` | A shell command waiting for approval |
| `subagents` | `subagent-batch.jsonl` | Two subagents sent off in parallel, one still working |

```toml
# The recording the gateway double plays back: a file name in fixtures/frames.
fixture = "approval.jsonl"
# The size of the terminal.
cols = 100
rows = 30

[[step]]
# Text that must be on the screen before the step goes on.
expect = ["Type a message"]
# Text to type, then keys to press, once the screen has settled.
type = "Run this exact shell command"
press = ["enter"]

[[step]]
expect = ["Approval needed", "1. Allow once"]
# Text that only a late capture shows. The scene is run again when it appears.
late = ["s left"]
```

`fixture` is a file name, never a path: the tool reads recordings from `fixtures/frames/` and
nowhere else. The recording must be a file of its own in that folder. A link is refused
wherever it points, and so is a name that leads out of the folder. The gateway double makes
the same check before it plays a recording, so neither can be pointed at a file outside the
repository's recordings. `press` takes `enter`, `esc`, `tab`, `space`, `backspace`, `up`, `down`, `left`,
`right`, `ctrl+c`, or one printable character. Any other key in a scene file is an error.

The last step's screen becomes the SVG. Every step's screen becomes one frame of the
asciicast.

## How a capture is timed

A scene file cannot ask for a pause. A step goes on when every text in `expect` is on the
screen and the screen has not changed for 300 milliseconds. Slow machines only make the
tool slower; they do not change the picture.

A step that never shows its text fails after 20 seconds (`--step-limit-ms` changes the
limit). The tool exits with status 1 and names the scene, the step and the missing text by
its place in the scene file, for example `expected text 2 of 4`. It does not print the
screen or the text it looked for. The screen has not been searched for private text at that
point, and an error is read in more places than the pictures are, such as a build log.

Some text depends on the clock, such as the approval prompt's count of seconds left, which
appears once a second has passed. A step lists such text under `late`. When it shows, the
scene is run again from the start, up to three times.

## Why the same input gives the same files

- The gateway double sends each recorded frame in recorded order. It sends a turn's frames
  when the client sends the request the recording shows next, so the screen is driven by the
  recording and by nothing else.
- Talaria runs with settings that take the clock and the machine off the screen: no start-up
  header, no moving spinner, no notifications, a fixed dark theme, and no saved history. Its
  environment is cleared, and its home is an empty temporary folder.
- The SVG is written from the screen's cells in a fixed order. The asciicast holds one whole
  screen per step at made-up times two seconds apart, never the raw output with its real
  timing.

`--check` draws every scene and compares the result with the kept files byte for byte.

## What may not be on the screen

Every scene is drawn before any file is written. Every screen of every scene, and both
files of every scene, are searched for text that must not be published or that would change
between runs:

- paths in a home folder or in a temporary folder, on macOS and on Linux, including the
  home folder of the root user, the tool's own temporary home and the home folder of whoever
  runs it
- links to a local file
- sign-in headers (`Authorization`, `Bearer`, `Cookie`) and words for a secret (`token`,
  `ticket`, `password`, `secret`, `api_key` and their spellings), in any letter case
- the user name and the host name, as whole words
- loopback addresses and the placeholder sign-in tokens the gateway double accepts
- dates and times of day
- the process ids of the tool, the gateway double and `talaria`, when they have four digits
  or more; a shorter number is on the screen for other reasons

A screen is searched row by row and again with its rows joined end to end, because a long
path is cut wherever a row ends.

One hit in one scene fails the run with status 1, and no file of any scene is written.
`--check` makes the same search before it compares. The error names the scene, the step and
the kind of text found, such as `a sign-in header`. It never repeats the text, the rest of
the screen or the temporary folder the scene ran in.

The search is deliberately broad. An answer that only mentions the word `token` fails too,
and such a scene needs a different recording or a different step to stop on.
`tools/demo/tests/integration.rs` runs the same kind of search over the kept files, so a
file edited by hand is caught too.

Recordings are redacted when they are made, and the pictures show them as recorded. A
redacted path appears as its placeholder, for example `<tmp>/notes.txt`.

## The SVG

Each picture paints its own background and names every colour, so it reads the same on a
light page and a dark one. It carries a `viewBox`, so it scales with the page. Text uses the
reader's monospace font, chosen from a list that ends in `monospace`. Each run of text is
placed at its column and fitted to the width of its cells, so columns line up whichever
font is used.

## Where it runs

- `cargo test` and `cargo nextest run` run the tool's own tests. They use two small shell
  scripts in place of `talaria` and the gateway double, so they are quick and need no
  release build. They also search the kept pictures for private text.
- The release gate `demo-scenes` in `tools/release/gates.tsv` runs `--check` against the
  release binary, as the tool does when it is run by hand without `--talaria`.
- The `rust-check` job in `.github/workflows/ci.yml` runs `--check` on Linux when a pull
  request changes `crates/talaria-tui`, `crates/talaria-cli`, `tools/demo`,
  `fixtures/frames` or `docs/images`. Other pull requests skip the check. The workflow's
  triggers are not filtered by path; a step inside the job decides, and it asks Git about
  those five places directly so that a file name Git prints in quotes still counts.
- In that job the scenes are drawn by the debug `talaria` binary and the debug gateway
  double, passed with `--talaria` and `--gateway`. The job has already built most of both,
  and a release build of its own took the step several minutes. The debug and release
  binaries draw the same bytes, so the kept files are the same either way.
