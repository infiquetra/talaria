# Remote sessions with Hermes 1.0.0

All three listeners opened an interactive Talaria session and completed a live prompt on
another machine. For a stable port, use the gateway's Webapp listener. An existing
self-hosted `hermes serve` dashboard also worked with its default relay. **Start from a
folder whose resolved absolute path exists on the gateway.** Sign-in, the probe and the
live test all passed even when a normal launch from a different folder failed.

## What each listener proved

Tested on 2026-12-12 with Talaria `09116a41` on macOS and stock Hermes Agent
`v1.0.0` (`2e0157dd930767521e3f9ed1a7f61a7b59a0576d`) on Linux. The remote checkout
and gateway identity were checked independently. The probe's `hermes_commit` comes
from Talaria's contract record, so it cannot identify the running server
(`crates/hermes-client/src/remote/capture.rs:144`).

Each run used a separate Secure Shell (SSH) local forward, a fresh disposable session
profile, a new remote entry and a fresh password sign-in. The probe signed in again.
The model was `minimax-m3.1-flash` on `ollama-cloud`. No messaging bots or scheduled
jobs were configured. Results below are live observations. Each count is for the
single exact integration test, with zero failures and zero ignored tests.

| Listener and configuration | Status, add and paste login | Ticket, socket and session authority | Interactive launch and probe | Live prompt |
| --- | --- | --- | --- | --- |
| Gateway alone, Webapp off, discovered port, `dashboard.public_url` | `native_pkce`, add 0, login 0 | Ticket issued, upgrade passed, authority true, describe passed | Shared folder opened, probe verified list and create | 1 passed |
| `hermes serve` on its own port, `dashboard.sessions` unset, `dashboard.public_url` | `native_pkce`, add 0, login 0 | Ticket issued, upgrade passed, authority true through relay, describe passed | Shared folder opened, probe verified list and create | 1 passed |
| `hermes webapp`, `webapp.enabled` true, configured port, `webapp.public_url` | `native_pkce`, add 0, login 0 | Ticket issued, upgrade passed, authority true, describe passed | Shared folder opened, probe verified list and create | 1 passed |

On **each** listener, `/api/status` required authentication and advertised the native
Proof Key for Code Exchange flow (`native_pkce`). The probe saw a 403 response for an
invalid ticket. A ticket from `/api/auth/ws-ticket` opened `/api/ws` with no subprotocol
echo. Talaria checks `session_authority` on `gateway.ready`, then calls
`runtime.describe` (`crates/hermes-client/src/connect.rs:566,627`). The probe's
`session.create` returned the requested profile. The separate live test created a
session, sent one `prompt.submit`, observed streamed text and matched the completed
reply to the admission and session (`crates/hermes-client/tests/integration/live_remote.rs:238-301`).

The Webapp changes the gateway's own listener to a stable address. It does not add a
second gateway. The Webapp run used a restarted gateway, a built bundle and confirmed
serving status. The dashboard relay ran in a separate process beside the gateway.
Hermes selects the URL setting in `gateway/run_api.py:262-266` and
`gateway/webapp_listener.py:3-13`. The self-hosted relay defaults and legacy exceptions
are in `hermes_cli/web_server_session_relay.py:41-64`.

### Sign-in through a forward

Talaria used `http://127.0.0.1:<local-port>` for the remote entry. The **browser also
needs a route to the configured public URL**. A loopback bind with only a loopback
public URL does not engage the sign-in gate (`hermes_cli/web_server_boundary.py:147-149,174-179`).
For each test, the public URL used a reserved non-loopback name. The scripted browser
followed the observed 302 redirect by routing that name through the same private
forward, preserving the requested host and cookies. All three password submissions
returned 200. The callback went to Talaria's paste prompt or the probe's local
callback listener. No manual click was needed.

This verifies a private tunnel with explicit browser routing. A local forward alone
does not set up that route. For public access, use a reachable, encrypted public URL.
The redirect logic is in Hermes `hermes_cli/dashboard_auth/routes.py:137-150,381-390`.

## Which folder opens?

The gateway's own listener produced these results with the same signed-in client.

| Launch folder | Live result |
| --- | --- |
| A local home subfolder verified absent on the gateway | New session refused as invalid, exit 1. No session row for that folder. |
| A directory created under `/tmp` on both machines | Also refused, exit 1. macOS resolved the path to `/private/tmp/…`, which was absent on Linux. |
| `/opt`, present at that exact path on both machines | The composer opened. The remote session database recorded `/opt`. A prompt completed and its reply was stored. |
| Continue with `-c` | The empty session was skipped. After a completed turn, `-c` in `/opt` reopened the conversation with its distinctive reply. The local-only folder reported no earlier session and exited 1. |

Talaria resolves the launch folder locally (`crates/talaria-cli/src/run.rs:7867-7869`)
and sends it as the working directory, `cwd` (`crates/talaria-app/src/launch.rs:166`,
`crates/talaria-app/src/sessions.rs:562`). Hermes checks that it is an absolute
directory on the server (`gateway/session_policy.py:458-460`). Matching paths do not
imply shared file contents. Both automated checks omit `cwd`
(`crates/hermes-client/src/remote/capture.rs:138` and
`crates/hermes-client/tests/integration/live_remote.rs:253-258`).

## What works remotely

Live command checks below used the gateway's own listener unless otherwise stated.
Source references are relative to Talaria's `crates/` directory. Source-only entries
describe the client behavior without claiming a live device or file transfer.

| Feature | Verdict | Evidence and limit |
| --- | --- | --- |
| Interactive `--remote` with explicit profile | Works | All three runs opened the composer from the matching folder. |
| New session from a missing path | Refused | Live exit 1, as above. |
| Continue latest (`-c`) | Works for matching history | Live results above. Talaria requests a workspace and checks the returned folder in `talaria-app/src/sessions.rs:293-310,577-583`. Hermes skips empty launches in `gateway/session_local_title.py:47-70`. |
| Print (`--print`) | Refused | Live exit 2. |
| Background (`--bg`) | Refused | Live exit 2. |
| Worktree (`--worktree`) | Refused | Live exit 2. The message names only print and background. |
| Name (`--name`) | Refused | Live exit 2 with the same message. All four checks share `talaria-cli/src/remote.rs:1276-1281`. |
| Fleet view inside the session | Silently absent | Enabled only for a local connection in `talaria-cli/src/run.rs:7935`. |
| Hivecode plan view | Refused | Review requires a local session in `talaria-app/src/app.rs:9833-9857`. |
| Gateway voice command and recording | Refused | Remote guard in `talaria-app/src/app.rs:7922-7928,8873-8875`. |
| Client audio relay | Refused by default | Client bridge permits remote audio only with `[voice] remote_audio = true`. See `talaria-app/src/config.rs:197-210` and `talaria-app/src/app.rs:8819-8829`. Audio quality and device access were untested. |
| File attachments | Works by path only. Local file transfer is silently absent. | Talaria checks the file locally, then sends the path without file data in `talaria-app/src/attachments.rs:978-993`. The gateway must see the intended file at that path. |
| Image attachments | Works at the client transport level | Talaria sends encoded bytes via `image.attach_bytes` in `talaria-app/src/attachments.rs:918-935`. No live image was submitted. |
| `talaria doctor --remote` | Works | Live exit 0. Checks saved sign-in and public status, not prompt completion. See `talaria-cli/src/doctor_cmd.rs:76-89,191-217` and `talaria-cli/src/remote.rs:865,987-998`. |
| Remote doctor with `--restart` | Refused | Live exit 2. |
| `talaria fleet --remote` | Refused | Live argument rejection, exit 2. |
| `talaria attach --remote` | Refused | Live argument rejection, exit 2. Use the top-level `--remote` option. |
| `talaria profiles --remote` | Refused | Live argument rejection, exit 2. |
| `talaria capabilities --remote` | Refused | Live unknown option, exit 2. |
| `talaria workflow --remote` | Refused | Live argument rejection, exit 2. This checks the command-line entry point. |

## Reproduce the checks

Use a fresh isolated configuration and a disposable `fixture` profile on the gateway.
Set `endpoint` to the tunnel address and `name` to a distinct local alias for each run.
Launch from a matching directory. Exit the interactive session before running the probe.

```sh
talaria remote add "$name" "$endpoint" --provider basic
talaria remote login "$name" --paste
talaria --remote "$name" --profile fixture
cargo run -p hermes-client --example remote_probe -- --remote "$name"
TALARIA_LIVE_REMOTE="$name" TALARIA_LIVE_PROFILE=fixture TALARIA_LIVE_REQUIRE=1 \
  cargo test -p hermes-client --test integration -- --ignored --exact live_remote::live_remote_attach_and_round_trip
```

The probe writes `fixtures/remote/probe.json` relative to its working directory. To
keep each sanitized capture separate, this study ran the probe from a different
scratch directory per listener with Cargo's `--manifest-path` pointing to the workspace
manifest. The tracked fixture stayed unchanged. Require exactly one test to run.
A broader filter also selects a separate test that waits for token refresh.

## Older gateways and follow-up work

For Hermes before 1.0, point the tunnel at the gateway's own listener or its Webapp
where available. Check gated sign-in and session authority before relying on it.
Hermes tag `v0.23.6` contains `gateway/webapp_listener.py` and lacks
`hermes_cli/web_server_session_relay.py`. Do not assume a standalone dashboard can
relay a session there. This is source guidance only. No older release was run.
Choose by capability and keep newer versions eligible.

1. **Fix remote session creation from a local-only folder.** Both missing paths failed
   while the matching path worked. Define how to select a gateway directory or use its
   default, then cover both cases before extending remote print and background mode
   in #892.
2. **Rewrite the remote guide and link it from the README.** Replace the blanket
   dashboard warning in `docs/remote-gateways.md:3-8` with three steps covering the
   listener and browser route, pairing, and launch from a matching folder. Include
   the table, the working remote doctor command and the exact integration command.
   The live test belongs to `integration` (`crates/hermes-client/tests/integration.rs:57-58`).
3. **Add a required remote round trip to the release checks alongside #616.**
   `tools/release/gates.tsv:26` omits it. Provide an isolated signed-in remote,
   fail on a skip or zero selected tests, and check interactive folder handling
   separately because the live prompt test omits the folder.
