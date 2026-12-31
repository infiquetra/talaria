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
  sign-in provider. Connections can refresh saved credentials, and a sign-out
  asks the gateway that gave them out to end the login. To stay local,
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
- **See what sessions have cost.** While the fleet view is open, Talaria asks your own Hermes gateway for its list of
  sessions, which has their costs. It asks when the view opens and after a turn has ended. Nothing goes to anybody else.
- **Post a review.** `talaria workflow post-review` uses `gh` to read the pull
  request, its reviews and its changed files, and the name of your account.
  After you type `yes` it sends the text it has shown you: the findings that AI
  models wrote about your code, with file names, lines, the reviewed commit and
  the id of the run. Everybody who can read the pull request can read them.
  Nothing is posted without that `yes`, and no other command and no workflow
  posts a review. See
  [what it takes out](workflows/builtins.md#post-the-findings-on-a-pull-request).
- **Use integrations.** Commands, external agents and configured helpers can
  contact their own services. A status command can run periodically. Leave
  unused helpers unconfigured. [Client voice](configuration.md#client-voice)
  uses local audio helpers and the selected Hermes speech service. Keep
  `remote_audio = false` to prevent sending recordings to a remote gateway.

### Voice: when Talaria listens and where the sound goes

Voice and read-aloud are off until you turn them on.

**When it listens.** Talaria starts a recording only when you press the record
key (`Alt+R`) or choose "Record or stop" in the menu, with voice on. It never
starts one by itself, also not after a reconnect. A wake word is a separate
Hermes setting; Talaria does not turn it on. While it records, every view shows
`REC` and the time.

**When it stops.** Press the key again, or press `Esc` in any view. While
Talaria records, `Esc` does only that. With client voice, `Esc`, `/voice stop`,
`/voice off`, `Ctrl+Z`, a session switch, a lost connection and quitting end the
recording and throw it away. It stops after 120 seconds at the latest. Gateway
voice also stops on silence and at the limit set in Hermes, normally 120
seconds. Hermes cannot throw a recording away: after `Esc` it still writes your
words down, and Talaria puts them into your draft and does not send them. When
you quit or switch, Talaria asks Hermes to stop and warns you if Hermes does not
confirm. If the connection drops, a gateway recording can go on until silence,
the limit or the next connection: then Talaria asks Hermes once to stop. If
Talaria is killed, it can go on until silence or the limit.

**Where the sound goes.** Gateway voice records on the gateway's machine, so
Talaria allows it only with a local gateway. Client voice records on your
computer with the helper program you chose. Talaria keeps that recording in
memory, writes no file and does not put the sound into flight recordings. It
sends the recording to your Hermes gateway. Hermes keeps a temporary file while
it works and passes the sound to the speech service of your profile, which can
be a cloud service. Read-aloud sends the text of replies to a speech service in
the same way. With client voice it sends nothing when no player is set or the
player is not there. Talaria stores no keys for speech services.

**Remote gateways.** Talaria sends no recording to a remote gateway unless you
set `remote_audio = true`. If something fails, it does not send the sound
anywhere else.

**What your words can do.** With client voice your words go into the message box
and wait for Enter, unless you set `client_submit_mode = "direct"`. With gateway
voice, Hermes's `voice.submit_mode` decides, and its default is to send at once
when the box is empty. Words sent at once go as an ordinary message: Talaria
does not run them as one of its own commands or as a shell command.

**Approvals.** A spoken word alone never approves anything in Talaria. In the
fleet view you can answer an approval by voice only if you say exactly one of
the shown options and then press Enter.

**Spoken alerts.** Client voice speaks alerts only for the kinds you list in
`[notifications] speech`.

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

**Routes of sub-agents.** `/models` reads the named routes of your Hermes and keeps them in memory while the page is
open. If one holds a key, the page shows `[key set]`. No part of a key is on the screen, in a file of Talaria or in a
flight recording.

**Models and workflows.** `~/.talaria/models.json` stores favourites, defaults
and the five most recent model switches per profile. Switching models updates
the recent list even if you skip saving a default. Hyper saves session modes in
`workflow-mode.json`. Use `/hyper off` to turn it off for that session.
Close Talaria and remove the relevant file to reset saved choices. Planning
and running workflows can also save drafts, prompts, results and journals
under `drafts/` and `runs/`. Skip these features to avoid those files.
[Workflow run folders](workflows/runner.md) and drafts remain after a flight
purge. Treat them as private.

**When Talaria was last closed.** `last-closed.json` in `~/.talaria/`, or in
`TALARIA_CONFIG_DIR` if you set it, has, for each
gateway and profile, the time at which you last closed Talaria, and the ids of the
session that was in front then. Talaria uses it to
[say what finished since](terminal-ui.md#what-finished-while-talaria-was-closed).
It has no titles, texts, paths or addresses: a gateway is a short hash. The empty
files `last-closed.json.lock` and `last-closed.json.<hash>.open` beside it tell
several windows apart. Commands such as `talaria -p` don't touch them. Close
Talaria and remove the files to start anew. To keep Talaria from writing them, make
`last-closed.json` read-only.

**Remote access.** Hyper and remote files use `~/.talaria/` unless you set
`TALARIA_CONFIG_DIR`. The file `remotes.toml` stores names, gateway addresses
and sign-in references. Each `remote-credentials/<name>.<id>/` directory holds
a gateway binding and an owner-only PKCE token file at
`remote-tokens/<name>.json` (Unix mode `0600`). It contains access and refresh
tokens and the gateway's id for the login. Keep this directory private. Run
`talaria remote logout <name>` to end the login on the gateway and delete the
local credentials, or `talaria remote remove <name>` to remove the saved remote
as well. The local credentials are deleted even if the gateway does not confirm
the end of the login. Talaria then says that it may [stay valid until it
expires](remote-gateways.md#what-a-sign-out-ends).

**Terminal integration.** When running in [Herdr](herdr-seat.md), Talaria can
report session state to the terminal and write a temporary file under
`~/.talaria/seats/` with session details and sanitized approval summaries.
Set `[herdr] report_state = false` to disable both.

### What Hermes learned about you

The tab [Learned](terminal-ui.md#what-hermes-has-learned) of `/memory-settings` shows the skills and
memories that Hermes keeps. Hermes stores them; Talaria keeps no copy. No text of this tab is in the
request log, a flight recording, a screen recording or a screen image: a request is recorded with its
name and without its contents, and the screen is left out while the tab is open.

When you correct a text in your editor, it stands in a file that only you can read, in a private folder
under `~/.talaria/editing/`, not in the shared folder for temporary files. The folder is removed when
the editor ends, also when it failed or when Talaria was closed. If Talaria was killed, the next visit
to the tab removes it. Your editor can keep copies in places of its own, such as an undo file or a
backup. When you copy a text, it goes to the clipboard of your terminal.

### Keys of toolsets

A key that you type in the [Toolsets tab of `/capabilities`](terminal-ui.md#choose-the-provider-of-a-toolset-and-enter-its-key)
goes to your Hermes gateway and to nobody else. Hermes stores it in the `.env` file of the profile and sends it to the
provider when the tool runs. Talaria writes it to no file. It is not in the prompt history, a flight
recording, a screen recording, a screen image or an error, also when Hermes refuses it: a recording has only how
many characters were in the field. The field is not part of the message box, so undo there can't bring it
back. Talaria erases the key from its memory when the request is made, when you leave the field and when it ends. It never asks
Hermes for a stored key, only if there is one.

An address, whose name ends in `_URL`, is readable on the screen while you type it. It is kept out of files in the same way.

### Shell hooks

The command of a [shell hook](terminal-ui.md#shell-hooks) can hold a key or a path. Of a command that looks as if it
had a key in it, the list of `/hooks` shows only the program. The details and the question show it exactly, because that is what Hermes will run. No command is in
a flight recording, a screen recording, a screen image or a request log: the calls are recorded without their contents,
of what you type or paste only that you did, and the screen is left out while the page is open. The notice
that you get when you closed the page too early has no command in it either. Talaria writes a command to no file. Hermes
stores it in the `config.yaml` of the profile, and allowed ones in `shell-hooks-allowlist.json` beside it. Hermes also
writes the command of each hook into its own log.

### Group chats

What `/rooms` shows and what you write there is treated as a [conversation](#what-stays-on-disk) is. A full flight recording that runs
while the page is open has what Hermes answered and what was on the screen: the names of rooms and members, their messages and
the commands they want to run. A screen recording has what was on the screen. A recording with `mode = "metadata"` has none of it, only that a room was read or something was sent to it. While the box of a room has a text, the screen is left out of a recording, and a
message that begins with a space is recorded without its text, as in a session. Unlike your prompts, what you write in a room is not in
`history.jsonl`. No name of a room and no message is in the
log. Talaria keeps a room in memory while it is open, and your drafts until you close Talaria. It writes neither to a file.

### Webhooks

Hermes keeps a secret with each [webhook](terminal-ui.md#webhooks), and a request with it is let in. Talaria never asks for it.
Of what Hermes tells about a webhook, only its name, its address, its target, its state, its profile, when it was made and
whether it has a secret are kept, and only while `/messaging` is open. Its description and its prompt are dropped, because
a person can have written a key into them. When Hermes refuses something, you see the number of the error and never its
words. The page is in no flight recording, screen recording or screen image, and the requests are recorded without the
name of the webhook. If you leave the page before Hermes answers a change, the notice about it in the conversation has
the name. `c` puts the command for a new one on the clipboard of your terminal; it has no secret in it.

### Instruction files

Where your instruction files are is in no request log and no flight recording: the answer of Hermes is
recorded with the name and the state of each file and without its path. The list of `/instructions`
is recorded with the same names. While a question there shows a whole path, the screen is left out. What is
in a file opened from that list appears only in your editor.

A file write approval can separately show the path and proposed changes sent by Hermes.
When the approval carries a diff, Talaria leaves its card and full screen diff out of
screen recordings. In recorded gateway frames it removes the diff, command excerpt and
description from that approval. A prompt, reply or tool result can still mention the file.

### Conversations of other programs

The session picker can show conversations of Claude Code and Codex. Hermes reads their logs on the
computer where it runs, and only after you press `s` in the picker. Talaria itself never opens these files.

What the list, the preview, the question and the copy show or hold is in no request log, no flight recording and no
screen recording: the calls are recorded with their names and without their contents, and the screen is
left out while these pages are open. The same goes for last turns that Talaria put into the prompt box, until
you send them.

When you say yes, Hermes keeps the conversation twice: as a read-only import, and as a new session with
the exact text, including anything secret in it. The new session is an ordinary one. From the moment
you open it, its history is recorded like that of any other session. So is a read-only import that you open.
To remove them, delete both sessions in Hermes.

### What you search for

A search in the [session picker](terminal-ui.md#find-a-conversation-by-what-was-said-in-it) goes to your
Hermes gateway and nowhere else. Hermes looks through the stored messages of your profiles. Talaria keeps the
lines that it finds only while the picker is open. The request for them is recorded with its name, without
your words and without the answer.

A flight recording with `mode = "full"` keeps what you type and what is on the screen. So your words are in
it, also in the request for the titles, and the lines you saw can be in its screen playback and images, as
titles are. Set `cast = false` and `snapshots = false` to leave the playback and the images out.

A line can come from any message, also from a web page that a tool read. Talaria shows control characters
as stand-ins and hides what looks like a credential. It can't know every secret: a password in an ordinary
sentence is shown.

Hermes writes a warning into its own log when a search takes longer than a second, and that line has your
words.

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
