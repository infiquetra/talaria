# Talaria

Talaria is a Rust terminal client for the Hermes agent gateway.
It owns the terminal experience; Hermes owns agent execution and durable sessions.

The last Python release is v0.6.5, preserved at [python-final](https://github.com/infiquetra/talaria/tree/python-final).

<!-- hermes-compat:start -->
hermes: tested against v1.0.0 (2e0157dd)
[docs/compatibility.md](docs/compatibility.md)
<!-- hermes-compat:end -->

## Install

Install: see [docs/install.md](docs/install.md) (Homebrew, release archives, or build from source).

## Build and check

Install Rust through rustup; the exact toolchain and components are pinned in
[rust-toolchain.toml](rust-toolchain.toml). A Rust installation without rustup ignores that file.
Install `cargo-nextest` once with `cargo install cargo-nextest --locked`.

```bash
cargo build --workspace
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo nextest run --workspace
cargo test --workspace --doc
cargo run -q -p talaria-cli -- --version
```

Install `cargo-llvm-cov` once with `cargo install cargo-llvm-cov --locked`.
Line coverage must be at least 80% across the workspace. Generated source under
`/generated/` is excluded; inline test code counts.

```bash
cargo llvm-cov nextest --workspace --ignore-filename-regex /generated/ --fail-under-lines 80
```

Run `tools/prepush.sh` for the complete local check; add `--bench` for benchmarks.
[The nextest configuration](.config/nextest.toml) keeps `retries = 0`, serializes
the two trybuild cases, and runs timing-sensitive cases without competing tests.
Failures stay visible on their first attempt.

Each crate collects ordinary integration suites in `tests/integration.rs`, with
the original suites as modules under `tests/integration/`. Shared helpers and
fixtures keep their existing paths. Named architecture, documentation, release
and live targets remain standalone, as do suites that require a fresh process
for signal handlers or cold syntax-highlighter state. Select a consolidated
suite with its module name, for example:

```bash
cargo nextest run -p talaria-core -E 'test(/memory_fields::/)'
```

## Workspace

```text
crates/flight-recorder/   Local flight recording, redaction and retention
crates/hermes-contract/   Generated protocol types and canonical events
crates/hermes-client/     Gateway discovery, transport and request correlation
crates/talaria-core/      Pure domain state and reducers
crates/talaria-app/       Application services and effect execution
crates/talaria-tui/       Terminal rendering, input and overlays
crates/talaria-workflow/  Detached workflow runner
crates/talaria-cli/       The talaria binary and command wiring
tools/contract-gen/      Future contract generation tools
tools/bench/             Future performance harness
fixtures/frames/         Redacted frame fixtures
```

The domain crates never import terminal libraries. Dependency boundaries are checked
by the layering tests. See [AGENTS.md](AGENTS.md) for contribution rules.
Keep this public repository free of secrets and private operational context.
No attribution lines belong in commits, PRs, code or generated documentation.

## Read next

- [Handoff](docs/handoff/2026-10-22-next-steps/README.md)
- [Roadmap](docs/handoff/2026-10-22-next-steps/07-roadmap-and-work-units.md)
- [Architecture](docs/handoff/2026-10-22-next-steps/05-architecture.md)
- [Architecture decisions](platform-specs/04-architecture/adrs/)
- [Changelog](CHANGELOG.md)
- [License](LICENSE)

- [Guide](docs/guide.md)
- [Hyper workflows](docs/workflows/hyper.md)
- [How Hermes signals reach Talaria](docs/hermes-signals.md)
- [Running Talaria as a Herdr seat](docs/herdr-seat.md)
- [Keybindings](docs/keybindings.md)
- [Configuration](docs/configuration.md)
- [Remote gateways](docs/remote-gateways.md)
- [Privacy and data](docs/privacy.md)
- [Report a security vulnerability](SECURITY.md)
- [Migrating from 0.6.5](docs/migrating-from-0.6.5.md)
