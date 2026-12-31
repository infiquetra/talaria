# Remote gateways

Talaria can open sessions on another machine by name. Hermes runs the commands
and keeps the sessions there. If you already have a gateway address and a
sign-in, start with [Pair and connect](#pair-and-connect).

## Choose a Hermes 1.0 listener

Start Hermes on the remote machine and enable an interactive dashboard sign-in
provider. Choose one of these three ways to reach its sessions. Configure the
public URL on the listener that receives the request.

| Listener | Setup |
| --- | --- |
| Gateway with Webapp off | Set `dashboard.public_url` to the public address. Point your tunnel at the gateway's current listener port. Check the port again after a restart. |
| `hermes webapp` | For a stable port, set `webapp.enabled` to `true` in Hermes's `config.yaml`. Set `webapp.port` and `webapp.public_url`. Make sure the Webapp bundle is built, restart the gateway and check `hermes webapp --status`. This uses the gateway's own listener. |
| Self-hosted `hermes serve` | Run the dashboard alongside the gateway. Set `dashboard.public_url` and point the tunnel at the dashboard port. On self-hosted Hermes 1.0 the default session relay forwards to the gateway. Leave `dashboard.sessions` unset or set it to `gateway`. |

All three completed a live prompt in the [Hermes 1.0.0 listener tests](explorations/remote-gateway-hermes-1-0.md).
Check the capabilities if you run another version. The sign-in service must
advertise `native_pkce` (Proof Key for Code Exchange) at `/api/status`.
Talaria obtains a ticket from `/api/auth/ws-ticket`, opens `/api/ws` and checks
for `session_authority: true` in `gateway.ready` before calling `runtime.describe`.
A dashboard in legacy mode cannot relay the session.

### Route the browser as well as the terminal

Use a reachable HTTPS address for public access. Talaria does not start the
tunnel. With a Secure Shell (SSH) local forward, Talaria can connect through
`http://127.0.0.1:<local-port>`, but the **browser must be able to reach
the configured public URL** after the sign-in redirect. A local forward alone
does not route that hostname. Arrange a browser route that preserves the
public host and cookies. On a loopback bind, a loopback public URL alone
leaves the sign-in gate off. Pasting the callback helps only after the
browser reaches the sign-in page.

## Pair and connect

Use a name such as `work` for the saved gateway. Replace the example address,
provider and profile with ones served by your gateway.

```sh
talaria remote add work https://gateway.example.com/hermes --provider basic
talaria remote login work
talaria doctor --remote work
talaria --remote work --profile fixture
```

`talaria --remote work` opens an interactive session. Use `--print` (`-p`) for one reply
or `--bg` to return as soon as Hermes accepts the prompt.

## Set a default gateway and profile

You can pair a gateway and save it as `[hermes] default_remote` with `talaria setup`.
Use `talaria setup --paste` or `--no-browser` when signing in without a local
browser. Bare `talaria` then attaches to that remote and `talaria doctor` checks
it. Launching with `--profile fixture` selects that profile on the same gateway.
Use `--remote <name>` for another gateway, or `--local` or `HERMES_HOME` for
local Hermes. You cannot combine `--local` and `--remote`.

To save a profile just for `work`, add `default_profile = "fixture"` to the
existing `[remotes.work]` table in `~/.talaria/remotes.toml`. You can also open
`/profiles` on that gateway and press `D` (Shift+D) on a served row. Press it
again to clear the override. An explicit `--profile` wins, followed by the
remote override, the global `[hermes] default_profile` and finally `default`.
Save `"default"` as the remote override to bypass a global choice.

The startup badge marks the saved choice. If that profile disappears, open
the gateway's default profile, then use `/profiles` to select a replacement.

```sh
talaria --remote work --profile default
```

Switching with `c` or resuming another profile with `/resume` stays on the same
gateway. If sign-in or connection fails, the current session stays attached.

Workflows run locally. If you have a `default_remote`, use
`talaria workflow --local --profile fixture run review.js` or set `HERMES_HOME`.
Without either, workflow commands exit 2 even with `--profile`. For a local run,
omitting `--profile` uses the global `[hermes] default_profile` when configured.

## Print and background commands

```sh
talaria --remote work -p "Summarize the last build"
talaria --remote work --cwd /srv/project -p "List the failing tests" --output-format json
talaria --remote work -p "Describe the project" --output-format stream-json
talaria --remote work --bg "Run the tests" --output-format json
```

With `[hermes] default_remote = "work"`, you can omit `--remote work`. The same profile
and folder rules apply. The default print format is text. The [print result](formats/print-result-v1.md)
and [stream](formats/stream-v1.md) use the same formats and exit codes as local runs.
Print mode submits one finite turn and detaches. A [background launch](formats/bg-result-v1.md)
can keep running after Talaria exits. If its status is `unknown`, check the session with
`talaria --remote work --resume <id>` before submitting the prompt again.

Print and background commands never open a browser. Talaria refreshes a saved sign-in
under a file lock. If you need to sign in, the command exits 4 with `not_started`.
Run `talaria remote login work` separately and retry.

Remote print and background commands refuse `-c` with exit 2. Use
`talaria --remote work -p --resume <id> "Follow up"` to continue a specific session.
Background commands always create a session. Worktrees belong to this machine, so
`--worktree` (`-w`), `--name` and `--base` require a local gateway. Pass `--local` to override
the saved remote.

## Manage hosts from chat

Open `/hosts` or `/remotes` to see the local gateway and your saved remotes. The list marks the
connected host and the saved startup default. Select a host to see its details. For a remote,
these include its gateway address, startup profile override, saved sign-in status and expiry, and
live gateway status and identity when available. Press `r` to refresh. The status bar can show
the current remote alias, such as `@work`, before the profile. It shows `@local` when connected
locally with saved remotes. In a narrow window, the host label gives way to Approvals.

Select another host and press `c` to switch. For a remote, you can enter an absolute folder path on
the remote machine or leave it blank to use the gateway's choice. Talaria opens a new session on
the selected host using its startup profile settings. Press Esc to cancel while
connecting. If you cancel or the connection fails, your current session stays open.
On success, the previous session stays on its gateway and can be resumed later.

Press `n` to add a remote or `e` to edit its gateway address, optional sign-in provider or startup
profile override. A gateway address change requires confirmation and ends the previous sign-in.
Switch away from a remote before changing its address or removing it with `d`.

Press `l` to sign in. Talaria opens the sign-in page in your browser and waits for the browser to
redirect to Talaria's temporary listener on your machine. If the browser cannot reach that
listener, open the displayed sign-in address in a browser and paste the full address the browser
was redirected to into the masked field in Talaria. Pasting submits it automatically. Press
Esc to cancel an active sign-in. Press `L` (Shift+L) to sign out of a saved remote: Talaria
[ends the login on the gateway](#what-a-sign-out-ends) and deletes the local credentials. It asks
first, because other Talaria windows that use the same sign-in lose their connection too.

Press `D` (Shift+D) on a remote to save it in `[hermes]` as `default_remote` for future launches.
Press `D` again on that remote or press `D` on `local` to clear the setting. See the
[Hosts keys](keybindings.md#hosts-keys) for all controls.

## Remote folders

The remote gateway runs on another machine, so this machine's folder is never sent to it. A new
session works in the gateway's own folder, and the session shows the folder the gateway
reports. To choose a folder on the gateway's machine, pass `--cwd` with an absolute path:

```sh
talaria --remote work --cwd /srv/project
talaria --remote work -c --cwd /srv/project
talaria --remote work -c
```

The path is sent exactly as typed and is never resolved on this machine. It must start with
`/` and contain no control characters or invisible marks; otherwise Talaria exits 2. If the gateway refuses the
folder, interactive Talaria exits 1 and names it. Print and background commands report
the folder refusal with `not_started` and exit 4. With `--cwd`, interactive `-c` opens the newest session in that
folder or below it, compared as text; a folder with a `..` part never matches, since only the
gateway can say where it leads. When the gateway's own lookup misses a session in a subfolder
of a Git repository, Talaria checks one page each of live and stored sessions and opens the
newest session whose folder matches. Without `--cwd`, `-c` opens the newest session of the profile on
that gateway. Later sessions started from this one, such as with `/clear`, also leave the
folder to the gateway when it reported none. `--cwd` needs a remote gateway, either `--remote` or `[hermes] default_remote`; a
local launch refuses it with exit 2. It cannot be combined with `--worktree` (`-w`),
`--name` or `--resume`. After a quit, the resume commands name `--remote` unless a
bare `talaria` reaches the same gateway. The commands include `--local` or
`--profile default` when a saved choice would send you to another gateway or profile.

## Sign-in and saved credentials

The optional path prefix is preserved. The normalized gateway URL for sign-in can be at most
4,096 bytes long. Remote names contain lowercase letters, digits and
hyphens, start with a letter or digit, and have at most 32 characters. `remote add` checks for
a gated listener offering `native_pkce`; `--no-check` defers that probe. HTTPS is required.
An SSH local forward may use `http://127.0.0.1:<port>` or `http://[::1]:<port>`; `localhost`
and other plain HTTP hosts are refused. Certificates are verified against platform roots.
There is no switch to disable verification.

Sign-in opens the system browser (`BROWSER`, otherwise `open` on macOS or `xdg-open` on Linux).
With `--no-browser`, or if opening fails, the authorization address is printed once to stderr.
Open that address to sign in. On a terminal without a local browser, use:

```sh
talaria remote login work --paste
```

Open the displayed address in a browser, then paste the address the browser was redirected
to into the waiting terminal. Echo is disabled during paste. The callback address includes
a code that expires after 120 seconds; do not share it. The loopback callback and paste race,
and the first one wins. Ctrl+C cancels; sign-in otherwise times out after ten minutes.
The Hermes release Talaria was tested against has no device-code sign-in.

```sh
talaria remote list
talaria remote status work
talaria remote logout work
talaria remote remove work
```

`list` reads saved state without making network requests. `status` refreshes when needed and
shows the verified user, display name, provider and expiry. `logout` signs out, and `remove`
signs out and forgets the remote.

### What a sign-out ends

A sign-out first asks the gateway to end the login and then deletes the local credentials. A
login that has ended opens nothing any more, on any computer. The web app of a gateway also closes
the connections that use it at once. So other Talaria windows with the same sign-in lose theirs.

The same happens to the old login when you change a remote's address or sign in again. Talaria
sends the tokens only to the address that gave them out, so a new address never sees the old ones.

The gateway has five seconds to answer. If it does not, or does not confirm the end, the local
credentials are deleted all the same, and Talaria says that the login may stay valid there until
it expires. Nobody can use it without a copy of the tokens, and it can be renewed only with such a
copy. A refresh token of the password provider in Hermes lasts 30 days. A login cannot be ended

- by a gateway that you cannot reach;
- by the web app of a gateway, if you signed in before it gave logins an id. A renewal does not
  add the id, and a new sign-in does not end the old login. Sign in again once, so that the next
  sign-out can end the new one, and let the old one expire;
- by `hermes serve` or `hermes dashboard`, if the sign-in provider has no way to end one.

If the login ends elsewhere, for example because you signed out in another copy of the same
credentials, the next connection or `status` says that the sign-in has ended, deletes the local
credentials and names `talaria remote login <name>`.

If a new sign-in is saved but Talaria cannot delete the previous credentials, the command
reports an error. The previous folder stays recorded as `pending_retirement` in `remotes.toml`.
Correct the reported problem and retry sign-in or logout. Logout and removal also keep the
folder name until Talaria can delete the token. If Talaria is stopped while it waits for the
gateway, the sign-in is still whole. Run the same command again.

The configuration root is a nonempty `TALARIA_CONFIG_DIR`, otherwise `~/.talaria`.
`remotes.toml` contains the names, URLs, optional providers, and each active sign-in folder name
(`sign_in`). Credentials are stored per sign-in under `remote-credentials/<name>.<id>/`
(directory mode 0700), with a `gateway` address binding file (mode 0600) alongside
`remote-tokens/<name>.json` (mode 0600, atomically replaced). Tokens without a matching `sign_in`
record in `remotes.toml` and matching `gateway` file are never used, including legacy unbound token
files from earlier releases (sign in once with `talaria remote login <name>` after upgrading). A
token file readable by other users is refused; its mode is never silently repaired. An unknown
token file version appears signed out.

Interactive attach never opens a browser. Missing credentials or a sign-in that has ended fail with exit
1 and a `talaria remote login <name>` next step. A temporarily unreachable provider or gateway keeps saved
credentials. Each reconnect refreshes if needed, mints a new single-use ticket, and checks the
selected profile. Long-lived tokens are sent only in HTTPS bodies, in the Authorization header or, to
sign out of a dashboard, in its session cookies; only the 30-second ticket goes in the WebSocket query.

If the WebSocket upgrade is refused, check the tunnel target, the listener's
public URL and whether chat is enabled. HTTP 404 means no `/api/ws` at that base.
HTTP 502–504 means the tunnel or gateway is unavailable. If session authority
is missing, check the dashboard relay or use the gateway's listener. A profile
mismatch means the remote does not serve the selected profile.

## What works remotely

The [original live checks](explorations/remote-gateway-hermes-1-0.md#what-works-remotely)
used an earlier Talaria build. The table includes the folder, print and
background support added since those checks. The attachment and audio rows
describe client behavior. The study did not test a live image or audio device.

| Feature | What to expect |
| --- | --- |
| Interactive `--remote work` with `--profile` | All three Hermes 1.0 listeners opened a session. Choose a served profile. |
| New session | Talaria omits the local folder. An invalid explicit `--cwd` on the gateway can still be refused. |
| Continue latest (`-c`) | Interactive only. Searches the profile, narrowed to the remote folder and its descendants when you supply `--cwd`. |
| Print (`--print`, `-p`) | Text, JSON and streaming JSON work. Use `--resume <id>` for an existing session. |
| Background (`--bg`) | Starts a new session. Check an unknown result before sending the prompt again. |
| Worktree (`--worktree`, `-w`) | Local only. A remote launch exits 2. |
| Worktree name (`--name`) | Local only. A remote launch exits 2. |
| Fleet view | Unavailable while connected to a remote. |
| Hyper plan review | Requires a local session. |
| Gateway voice commands and recording | Unavailable on a remote. The menu and the notice name `[voice] backend`, because client voice can work there. |
| [Client voice](configuration.md#client-voice) | Records and plays on your own computer. Sends no recording to a remote unless you set `remote_audio = true` in `[voice]`. |
| File attachments | Talaria checks the file locally and sends the path only. The gateway must see the intended file there. |
| Image attachments | Talaria sends encoded image bytes with `image.attach_bytes`. |
| Pages for Hermes itself, such as `/mcp` and `/config` | Some work, some in part, some only on this computer. See [Which pages work remotely](#which-pages-work-remotely). |
| `talaria doctor --remote work` | Exited 0 in the live check. Inspects saved sign-in and public status. A prompt can still fail. |
| Remote doctor with `--restart` | Exits 2. Restart Hermes on the gateway machine. |
| `talaria fleet --remote` | Exits 2. Fleet requires a local gateway. |
| `talaria attach --remote` | Exits 2. Use `talaria --remote work`. |
| `talaria profiles --remote` | Exits 2. Use `/profiles` in a remote session. |
| `talaria capabilities --remote` | Exits 2. This command has no remote option. |
| `talaria workflow --remote` | Exits 2. With a saved remote, use `talaria workflow --local`. |

## Which pages work remotely

While a remote is chosen, no page shows or changes the Hermes on this computer. That also counts
while Talaria connects to the remote or has lost it. What a page can't do for the remote, it says in
its place, with the name of the remote and a way that works: usually to start `talaria` on that computer
and open the page there. Its command stays in the slash list, with the reason in place of the description.

| Page | On a remote |
| --- | --- |
| `/model`, `/hosts`, `/resume`, `/theme` | Work. |
| `/profiles` | Works. The models of a profile, a rename and a delete are only on that computer. The name that Talaria shows for `default` can be changed. |
| `/capabilities` | In part. **Plugins** and **Skill hub** show and change the remote. In Plugins, `u` looks for new versions there and updates them there, but Talaria can't read afterwards what the new version may do. A skill from the hub is installed there after its own scan, which Talaria can't show before. The search of the hub fails in Hermes v1.1.1; page through the list with `n` and `p` instead. **Skills** with removing and updating them, **Toolsets**, choosing a source of the hub and the list of plugins to choose from are only on that computer. |
| `/mcp` | In part. The servers, their state and their tools, adding, removing, testing, keys, sign-in and `/mcp apply` work. Switching a server or single tools on and off is only on that computer. |
| `/cron` | In part. The jobs, a new job, pause, resume, remove and the Inbox work. Run now, stop, edit, the run history and the list of messaging targets are only on that computer. |
| `/providers` | In part. The list of providers with their models works, and so do saving and removing a key. A key goes to the remote only; Talaria does not check it first. **Keys**, **Accounts**, **Endpoints**, an account sign-in and the key of OpenRouter are only on that computer. |
| `/config`, `/models`, `/memory-settings`, `/doctor`, `/messaging`, `/connectors`, `/kanban`, `/configure`, `/fleet`, `/hooks` | Only on that computer. For the health check of a remote, run `talaria doctor --remote work`. |
| `/rooms` | Works. An approval that a member waits for can be answered only on that computer. |
| `/permissions rules` | Only on that computer. The approval mode works. |
| A workflow run on the screen | Workflows run on your own computer, and its view keeps reading the files of the run. The live text of its agents and opening the session of one need the Hermes here, so they are off until you switch back. |

## Verify a release against a live gateway

Set `TALARIA_CONFIG_DIR` to an isolated configuration folder with a saved remote,
a fresh `talaria remote login` and a disposable profile. The required `live-remote` operator gate sends a real
prompt. From a clean checkout, run it against the same gateway you signed in to.
Use `TALARIA_LIVE_PROFILE=default` if the gateway serves only `default` and you
have permission to create a test session there. Leaving the profile unset selects
`fixture`. The test checks the saved gateway binding. Only when the remote has
no `sign_in` record can the test use the separate probe's sign-in. Use a fresh
configuration for each gateway so the probe's credentials stay isolated.

```sh
TALARIA_LIVE_REMOTE=work TALARIA_LIVE_PROFILE=fixture sh tools/release/rc.sh run --class operator --only live-remote
```

To run the underlying test directly, replace `<name>` with the saved remote
alias before running this command.

```text
TALARIA_LIVE_REMOTE=<name> TALARIA_LIVE_PROFILE=fixture TALARIA_LIVE_REQUIRE=1 cargo test --locked -p hermes-client --test integration -- --ignored --exact live_remote::live_remote_attach_and_round_trip
```

Expect `1 passed`, zero failures and zero ignored tests. The test creates a
session, submits one finite prompt and checks that streamed text ends with the
expected reply for that session and admission. A broader filter can also select
a test that waits for token refresh. With an empty or unset remote name, the
gate command exits 77 and the release runner reports a required skip. A
`SKIPPED` result or zero passing tests cannot qualify a release.

**Check the folder separately.** The live test omits `cwd`. Start
`talaria --remote work` without `--cwd` from a directory that exists only on
your machine. Confirm the session opens in the gateway's chosen folder.
Then run `talaria --remote work --cwd /srv/project` with a directory that exists
on the gateway. Confirm that Hermes reports the requested folder. The two
machines need no matching directories.

### Optional listener probe

Use `--record` for ordinary recordings. Talaria redacts credentials before
writing to disk. Only the explicit `remote_probe` example records sanitized
HTTP traffic. It signs in separately, requires a `fixture` profile and creates
one empty session. It writes `fixtures/remote/probe.json` in the working
directory, so use a scratch directory to keep release checkouts clean.

```sh
cargo run --locked --manifest-path /path/to/talaria/Cargo.toml -p hermes-client --example remote_probe -- --remote work
```

The probe checks routing. Only a completed live round trip verifies a prompt.
