# Contributing to Talaria

Read [AGENTS.md](AGENTS.md) for the contribution rules. The
[patterns guide](docs/agents/patterns.md) shows where to put a change and how to test it.

## Build and check

Install Rust through rustup so the checkout uses the compiler and components in
[rust-toolchain.toml](rust-toolchain.toml). Install the test and coverage tools once.

```bash
cargo install cargo-nextest --locked
cargo install cargo-llvm-cov --locked
```

From the repository root, build the workspace, check the binary and run the tests.

```bash
cargo build --workspace
cargo run -q -p talaria-cli -- --version
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo nextest run --workspace
cargo test --workspace --doc
```

Run `tools/prepush.sh` for the full local check. Add `--bench` to include benchmarks.

## Run a focused test

Most integration suites are modules under `tests/integration/` registered in
`tests/integration.rs` in each crate. Select a module by its test name prefix.

```bash
cargo nextest run -p talaria-core -E 'test(/memory_fields::/)'
```

Some architecture, documentation, release and live checks have separate test
targets. So do suites that need a fresh process for signal handlers or syntax
highlighting. Run the documentation and repository checks together with
`cargo test --locked -p talaria-cli --test docs --test repository`.

The [nextest configuration](.config/nextest.toml) disables retries, runs the two
trybuild cases one at a time and gives timing-sensitive tests exclusive use of
the test workers.

## Coverage

The workspace must reach 80% line coverage. Inline tests count toward coverage.
The command excludes generated source under `/generated/`.

```bash
cargo llvm-cov nextest --workspace --ignore-filename-regex /generated/ --fail-under-lines 80
```

## Workspace

| Path | What lives here |
| --- | --- |
| `crates/talaria-cli/` | The `talaria` binary and command wiring |
| `crates/talaria-tui/` | Terminal rendering, input and overlays |
| `crates/talaria-app/` | Application services and effect execution |
| `crates/talaria-core/` | Domain state and reducers |
| `crates/talaria-workflow/` | Detached workflow runner |
| `crates/hermes-client/` | Gateway discovery, transport and request correlation |
| `crates/hermes-contract/` | Generated protocol types and canonical events |
| `tools/contract-gen/` | Hermes contract generator |
| `tools/hermes-lab/` | Live checks against stock Hermes with a scripted model |
| `tools/bench/` | Performance harness and budgets |
| `fixtures/frames/` | Redacted gateway frames for tests |

See the [architecture decisions](platform-specs/04-architecture/adrs/) for the
design and the [layering tests](crates/talaria-core/tests/layering.rs) for the
dependency checks. The [workspace manifest](Cargo.toml) lists the external
`flight-recorder` library used for local recordings.
