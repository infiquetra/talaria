# Talaria update result

`talaria update --check --json` prints one object on standard output. The check
reads the latest release without installing it or starting a flight recording.

```json
{
  "format": "talaria.update.v1",
  "current_version": "0.9.8",
  "latest_version": "0.9.9",
  "update_available": true,
  "install_kind": "standalone"
}
```

| Field | Meaning |
| --- | --- |
| `format` | Always `talaria.update.v1`. |
| `current_version` | Version of the program that started the command. |
| `latest_version` | Latest GitHub release, without the leading `v`. |
| `update_available` | Whether the latest version is newer than the version installed at the end of the command. |
| `install_kind` | `homebrew`, `source-build` or `standalone`, based on the resolved executable path. |

`talaria update --yes --json` adds `installed_version` and `attestation`.
The installed version can still be behind the release when Homebrew's tap
has yet to catch up. The attestation is `verified` when the GitHub command
line tool verified the build, `unavailable` when the tool was missing,
signed out or without a `gh attestation` command (use GitHub CLI 2.50.0 or
newer), and `null` when no standalone installation was attempted.
Use `--require-attestation` to stop if verification is unavailable.

Installing with `--version vX.Y.Z` selects that exact standalone release and
skips the latest release lookup. Both `latest_version` and `update_available`
are then `null`. A read-only check always reports the latest release.

Prompts, notices and errors go to standard error. An error has no result object.

| Exit | Meaning |
| --- | --- |
| 0 | Check completed, already current, standalone installed, or Homebrew upgrade completed. A newer release can still be available. |
| 1 | Release lookup, download, verification, version check, installation or Homebrew failed. Also used for a source build or a linked or unwritable standalone destination. |
| 2 | Invalid arguments, missing confirmation, or Homebrew with a pinned version or required attestation. |

See [Updating Talaria](../install.md#updating-talaria) for examples.
