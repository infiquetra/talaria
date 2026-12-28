# Privacy and data

**Full flight recording and saved prompt history are on by default.** To stop
both, edit the corresponding sections of `~/.talaria/config.toml` and restart
Talaria. Use `talaria config check` to check the file before starting again.

```toml
[flight]
mode = "off"

[history]
save = false
```

For one launch, `--no-flight` disables flight recording. Prompt history has its
own setting. Neither control removes existing files or changes what Hermes
keeps. If the main file is missing, Talaria uses the defaults. If it is unreadable
or has a syntax error, an older `config.toml.last-good` backup can restore
recording, history or a different gateway. Check the
[startup notice and recovery instructions](configuration.md#checking-and-recovering-local-settings).

## What goes over the network

For ordinary chat, Talaria sends session requests only to the Hermes gateway
you select. That includes submitted text, attachments, tool decisions and
session controls. Adding an image can upload its bytes before you submit the
prompt. Hermes manages durable sessions and can send data to model providers
and tools. This also applies when you choose a local gateway with `--local`.

Talaria sends no telemetry or analytics to the project, performs no automatic
update checks and creates no public share links. Model refresh asks Hermes.
For local profiles, Talaria can read Hermes’s `models_dev_cache.json` from disk
to fill in model details. Talaria never contacts `models.dev` itself.

Other destinations depend on what you choose to do.

- **Sign in.** Adding a remote normally probes that gateway. Remote login uses
  a browser and Proof Key for Code Exchange (PKCE) with the gateway and its
  sign-in provider. Connections can refresh saved credentials. To stay local,
  use `--local` and skip remote setup. See [Remote gateways](remote-gateways.md)
  for browser sign-in, status requests and sign-out.
- **Update or install.** When you explicitly run `talaria update`, including
  `--check`, Talaria can contact GitHub Releases. Installation can download
  release files, use Homebrew or run GitHub’s `gh` tool to verify an attestation.
  Skip the command to avoid these requests. Guided Hermes installation can
  also run an upstream installer with your consent. See [installation](install.md).
- **Work with repositories.** Preparing a worktree can run `git` to fetch from
  the repository’s remote. Opening Fleet or Review can automatically use a
  signed-in `gh` to look up pull requests by repository and branch. A push or
  draft pull request can publish work. Avoid those actions and views to skip
  these requests.
- **Use integrations.** Commands, external agents and configured helpers can
  contact their own services. A status command can run periodically. Leave
  unused helpers unconfigured. [Client voice](configuration.md#client-voice)
  uses local audio helpers and the selected Hermes speech service. Keep
  `remote_audio = false` to prevent sending recordings to a remote gateway.

## What stays on disk

**Flight recordings.** The default folder is `~/.talaria/flights/`. With
`mode = "full"`, redacted recordings can still contain prompts, replies and
tool output. The defaults `cast = true` and `snapshots = true` include terminal
playback and screen images. The playback shows the finished rows above the
input area as well. While you type, and while a secret or an incognito session
is on the screen, it only shows that something was hidden. Set either to
`false` to omit it. With
`mode = "metadata"`, Talaria keeps event structure, timing and hashed
identifiers. Use `[flight] mode = "off"` to stop new recordings.

The default `max_age_days = 14` and 512-mebibyte size limit apply to inactive,
unpinned recordings. Pinned recordings can last longer. Preview removal with
`talaria flight purge --all --include-pinned --dry-run`. Omit `--dry-run` to
remove the selected inactive recordings. [Flight settings](configuration.md#local-flight-recordings)
explain directory overrides. A separate `--record PATH` saves a gateway frame
log even with flights off. Omit that option to avoid it.

**Prompt history.** With `[history] save = true`, `~/.talaria/history.jsonl`
can contain prompt and slash command text, timestamps and workspace paths.
Start a prompt with a space to keep it out of disk history. Hermes still
receives it when submitted. Set `[history] save = false` to stop reading and
writing the file. In-session recall remains available. To clear old entries,
close Talaria and remove that file.

**Models and workflows.** `~/.talaria/models.json` stores favourites, defaults
and the five most recent model switches per profile. Switching models updates
the recent list even if you skip saving a default. Hyper saves session modes in
`workflow-mode.json`. Use `/hyper off` to turn it off for that session.
Close Talaria and remove the relevant file to reset saved choices. Planning
and running workflows can also save drafts, prompts, results and journals
under `drafts/` and `runs/`. Skip these features to avoid those files.
[Workflow run folders](workflows/runner.md) and drafts remain after a flight
purge. Treat them as private.

**Remote access.** Hyper and remote files use `~/.talaria/` unless you set
`TALARIA_CONFIG_DIR`. The file `remotes.toml` stores names, gateway addresses
and sign-in references. Each `remote-credentials/<name>.<id>/` directory holds
a gateway binding and an owner-only PKCE token file at
`remote-tokens/<name>.json` (Unix mode `0600`). It contains access and refresh
tokens. Keep this directory private. Run `talaria remote logout <name>` to
delete local credentials or `talaria remote remove <name>` to remove the saved
remote as well. Local logout does not revoke tokens on the server.

**Terminal integration.** When running in [Herdr](herdr-seat.md), Talaria can
report session state to the terminal and write a temporary file under
`~/.talaria/seats/` with session details and sanitized approval summaries.
Set `[herdr] report_state = false` to disable both.

## Before you share anything

A clip from `talaria flight clip` is a recording of your screen. Only credentials are removed from it. Prompts, replies, tool
output, names and paths stay in it, and so do the notes of your bookmarks. Talaria shows every line and every note before it
writes the file, never shortened, and writes nothing until you type `yes` or pass `--yes`. The file has owner-only permissions
(Unix mode `0600`), lies outside the flight store and is not removed with your flights. Talaria uploads nothing and makes no
link to share. To share the course of a session without its text, use `talaria flight report` instead.

Review exported transcripts, logs and [flight reports](formats/flight-report-v1.md)
before sharing them. Talaria writes reports locally and leaves uploading to you.
Redaction can leave sensitive context. Keep sign-in addresses and credentials
out of reports. For a suspected vulnerability, follow the
[security policy](../SECURITY.md).
