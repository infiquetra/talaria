# Remote gateways

Talaria can connect to an operator-managed Hermes gateway through a TLS tunnel. On the
remote machine, run Hermes, enable an interactive dashboard sign-in
provider, and set `dashboard.public_url` to the tunnel's public HTTPS address. Forward the
tunnel to the gateway's **own** listener, which carries the session authority. Its port is
random at each gateway start; arrange the tunnel target accordingly. A standalone dashboard
listener cannot serve a Talaria session. Talaria does not launch or configure the tunnel.

```sh
talaria remote add work https://gateway.example.com/hermes --provider basic
talaria remote login work
talaria --remote work --profile fixture
```

`talaria --remote work` opens an interactive session. Use `--print` (`-p`) for one reply
or `--bg` to return as soon as Hermes accepts the prompt.

You can pair a gateway and save it as `[hermes] default_remote` with `talaria setup`. Use `talaria setup --paste` or `--no-browser` when signing in without a local browser. Bare `talaria` then attaches to that remote and `talaria doctor` checks it. Launching with `--profile fixture` selects that profile on the same gateway. Use `--remote <name>` for another gateway, or `--local` or `HERMES_HOME` for local Hermes. You cannot combine `--local` and `--remote`.

To save a profile just for `work`, add `default_profile = "fixture"` to the existing `[remotes.work]` table in `~/.talaria/remotes.toml`. You can also open `/profiles` on that gateway and press `D` (Shift+D) on a served row. Press it again to clear the override. A remote override takes precedence over the global `[hermes] default_profile`, which falls back to `default`. An explicit `--profile` wins over both. Save `"default"` as the remote override to bypass a global choice.

Workflows run locally. If you have a `default_remote`, use
`talaria workflow --local --profile fixture run review.js` or set `HERMES_HOME`.
Without either, workflow commands exit 2 even with `--profile`. For a local run,
omitting `--profile` uses the global `[hermes] default_profile` when configured.

The startup badge marks the saved choice. If it disappears from the gateway, use `talaria --remote work --profile default` to reopen the picker and select a replacement. Switching with `c` or resuming another profile with `/resume` stays on the same gateway. If sign-in or connection fails, the current session stays attached.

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
`--worktree` (`-w`) and `--name` require a local gateway. Pass `--local` to override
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
the selected host using its startup profile settings. If connecting fails, your current session
stays open. On success, the previous session stays on its gateway and can be resumed later.

Press `n` to add a remote or `e` to edit its gateway address, optional sign-in provider or startup
profile override. A gateway address change requires confirmation and retires the previous sign-in.
Switch away from a remote before changing its address or removing it with `d`.

Press `l` to sign in. Talaria opens the sign-in page in your browser and waits for the browser to
redirect to Talaria's temporary listener on your machine. If the browser cannot reach that
listener, open the displayed sign-in address in a browser and paste the full address the browser
was redirected to into the masked field in Talaria. Pasting submits it automatically. Press
Esc to cancel an active sign-in. Press `L` (Shift+L) to sign out of a saved remote and delete its
local credentials.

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
of a Git repository, Talaria reads one page of the gateway's session list and opens the newest
session whose folder matches. Without `--cwd`, `-c` opens the newest session of the profile on
that gateway. Later sessions started from this one, such as with `/clear`, also leave the
folder to the gateway when it reported none. `--cwd` needs a remote gateway, either `--remote` or `[hermes] default_remote`; a
local launch refuses it with exit 2. It cannot be combined with `--worktree` (`-w`),
`--name` or `--resume`. After a quit, the resume commands name `--remote` unless a
bare `talaria` reaches the same gateway. The commands include `--local` or
`--profile default` when a saved choice would send you to another gateway or profile.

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
shows the verified user, display name, provider and expiry. Logout deletes local credentials;
Hermes's native routes provide no revoke endpoint. Removing a remote also deletes its tokens.

If a new sign-in is saved but Talaria cannot delete the previous credentials, the command
reports an error. The previous folder stays recorded as `pending_retirement` in `remotes.toml`.
Correct the reported problem and retry sign-in or logout. Logout and removal also keep the
folder name until Talaria can delete the token.

The configuration root is a nonempty `TALARIA_CONFIG_DIR`, otherwise `~/.talaria`.
`remotes.toml` contains the names, URLs, optional providers, and each active sign-in folder name
(`sign_in`). Credentials are stored per sign-in under `remote-credentials/<name>.<id>/`
(directory mode 0700), with a `gateway` address binding file (mode 0600) alongside
`remote-tokens/<name>.json` (mode 0600, atomically replaced). Tokens without a matching `sign_in`
record in `remotes.toml` and matching `gateway` file are never used, including legacy unbound token
files from earlier releases (sign in once with `talaria remote login <name>` after upgrading). A
token file readable by other users is refused; its mode is never silently repaired. An unknown
token file version appears signed out.

Interactive attach never opens a browser. Missing credentials or an expired refresh session fail with exit
1 and a `talaria remote login <name>` next step. A temporarily unreachable provider keeps saved
credentials. Each reconnect refreshes if needed, mints a new single-use ticket, and checks the
selected profile. Long-lived tokens are sent only in HTTPS bodies or the Authorization header;
only the 30-second ticket goes in the WebSocket query.

If the WebSocket upgrade is refused, check the tunnel target, `dashboard.public_url` host
acceptance, and whether chat is enabled. HTTP 404 means no `/api/ws` at that base; HTTP 502–504
means the tunnel or gateway is unavailable. A missing session authority means the tunnel must
point at the gateway's own listener. A profile mismatch means the remote does not serve the
selected profile. The local fleet and remote workflows are outside this connection mode.

Recordings use the usual `--record` option. Credentials are redacted before disk. HTTP traffic
is captured only by the explicit `remote_probe` example, through the remote capture sanitizer.
The probe requires operator-managed remote infrastructure and a fresh browser sign-in:

```sh
cargo run -p hermes-client --example remote_probe -- --remote work
TALARIA_LIVE_REMOTE=work cargo test -p hermes-client --test live_remote -- --ignored
```

The probe writes sanitized `fixtures/remote/probe.json` and creates one empty session in the
`fixture` profile to verify routing. Neither mock tests nor a skipped live test establish live
tunnel acceptance.
