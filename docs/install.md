# Installing Talaria

Talaria is one program, `talaria`. Hermes v0.23.0 is the oldest gateway tested with this client.
Run `talaria doctor` after installing to check the connection. It notes an older gateway, and Talaria still attempts to connect.

## Homebrew (macOS and Linux)

```bash
brew install infiquetra/talaria/talaria
brew upgrade talaria
brew uninstall talaria
```

The tap lives in the `homebrew-talaria` repository in the `infiquetra`
organization; use the full name `infiquetra/talaria/talaria` when installing.

Release archives are available as soon as a final version is published. Homebrew
offers the previous version until a maintainer merges the formula update in a
reviewed pull request. The daily install check allows 24 hours for that review.
For the new version during this window, use the release archive below.

## Updating Talaria

Run a check to see the current version, latest release and installation method.
It reads GitHub's latest release address without downloading an archive, writing
files or starting a flight recording. Talaria checks only when you ask.

```bash
talaria update --check
talaria update --check --json
talaria update
```

Review the proposed change and answer `y` to install. For scripts, use
`talaria update --yes` (or `-y`). Without a terminal, installation requires
that flag. See the [update result and exit codes](formats/update-v1.md).

- **Homebrew** runs `brew upgrade infiquetra/talaria/talaria` after confirmation,
  then checks the linked program's version. A message tells you if the tap is
  still behind. Homebrew cannot honor `--version` or `--require-attestation`.
- **Standalone** verifies the archive against the release's SHA-256 checksum.
  That verifies the download matches the list. To verify who built it,
  Talaria also runs `gh attestation verify` when the GitHub command line tool
  is installed and signed in. A failed verification stops the update. If the
  tool is missing or signed out, Talaria prints a notice and continues unless
  you require an attestation.
- **Source builds** stay in place. Run `git pull && cargo build --release`
  in the checkout, or install a standalone release archive.

For a standalone installation you can require build verification, or
select an exact release tag to upgrade or roll back.

```bash
talaria update --require-attestation
talaria update --version v0.9.7
```

The executable and its containing folder must be writable and cannot be
symbolic links. Talaria checks the staged executable's version before replacing
the old file in a single rename. A failed check leaves your program in place.
Running sessions continue on their original version. Start a new session to
use the installed version.

## Release archives

Each release supplies four archives named `talaria-<version>-<target>.tar.gz`
and a `SHA256SUMS` file:

| target | machines |
| --- | --- |
| `aarch64-apple-darwin` | Apple silicon Macs |
| `x86_64-apple-darwin` | Intel Macs |
| `x86_64-unknown-linux-musl` | 64-bit Intel or AMD Linux |
| `aarch64-unknown-linux-musl` | 64-bit Arm Linux |

Replace `<version>` and `<target>` with the release version and the appropriate
target. Download the archive and checksums with the GitHub CLI:

```bash
gh release download 'v<version>' --repo infiquetra/talaria \
  --pattern 'talaria-<version>-<target>.tar.gz' --pattern SHA256SUMS
```

Check the downloaded file using the command for your system:

```bash
# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
# Linux
sha256sum -c SHA256SUMS --ignore-missing
```

Verify its build provenance, unpack it, and install the program into a directory
on your path:

```bash
gh attestation verify 'talaria-<version>-<target>.tar.gz' --repo infiquetra/talaria
tar -xzf 'talaria-<version>-<target>.tar.gz'
mkdir -p ~/.local/bin
install -m 755 'talaria-<version>-<target>/talaria' ~/.local/bin/
```

### macOS and downloads from a browser

A browser download may carry a quarantine mark and macOS may refuse to run the
program because these builds are not notarised. Downloads made with `gh release
download` or `curl` do not add that mark. If you used a browser, verify the
checksum and attestation first, then remove the mark from the one program with
`xattr -d com.apple.quarantine talaria`.

## Build from source

Install Rust with rustup; `rust-toolchain.toml` selects the required toolchain.
From the repository root, run:

```bash
cargo build --release
```

The binary is `target/release/talaria`.

## Guided setup

After installing `talaria`, run `talaria setup` in an interactive terminal to install local Hermes (after showing and confirming the upstream install command), adopt an existing local Hermes binary and home directory read-only, or pair a remote gateway. Run `talaria setup --check` to verify the resolved target without changing any files.

## Package registries

Do not install Talaria from crates.io, npm or the Python Package Index: nothing is published there under the name `talaria`, so those packages are someone else's software.
