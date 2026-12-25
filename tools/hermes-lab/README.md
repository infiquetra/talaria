# Hermes lab

One command starts stock Hermes at a release tag on this machine, with a scripted model behind it,
and runs the checks that need a live gateway:

```sh
python3 tools/hermes-lab/lab.py run --tag v1.1.1
```

`--tag latest` takes the newest stable release. Without `--only` it runs `smoke-phase1`,
`smoke-phase2a` and `live-tests`, by the commands in [the gate list](../release/gates.tsv). The tests go on after a failure, so
one run shows everything that broke.

| Command | What it does |
|---|---|
| `run --tag T [--only CHECK]...` | Starts the lab, runs the checks and stops the lab again. A lab that already ran keeps running. |
| `start --tag T` | Starts the lab and prints its `HERMES_HOME`, for a check or a session by hand. |
| `status --tag T` | Exits 0 when the lab runs. |
| `stop --tag T` | Stops the processes this lab started and no others. |

Exit codes: 0 passed, 1 a check failed, 2 the lab could not start or the request was refused.

**A pass here is feedback for a developer.** It is not release evidence and never an operator
check: the model is a script, and nobody looked at the screen.

## What it needs

Python 3.9 or newer, `git`, [`uv`](https://docs.astral.sh/uv/) and the pinned Rust toolchain. The
smoke checks also need [Herdr](https://herdr.dev) on `PATH`, and `smoke-phase2a` needs `tmux`. Build the binary first with
`cargo build --release -p talaria-cli`: the smoke check drives `target/release/talaria`.

## What it keeps

Each release has a folder under `~/.cache/talaria-lab` (or `--dir`, or `TALARIA_LAB_DIR`) with the
Hermes source at the tag, its Python environment, a home folder and the logs: about 1 GB. The second
start of a release takes seconds. Releases run side by side. To start afresh, stop the lab and delete
that release's folder. Do that after a gateway was killed in the middle of a turn: Hermes goes on listing the
session as working, and the checks that wait for a quiet screen then fail. The path must be short, because Hermes and Herdr put sockets in it.

## What keeps it apart

- Hermes is a clone of the tag. The lab refuses to start when that clone was changed, and when the
  gateway reports another commit.
- The gateway gets a clean environment, a home folder of its own and a dummy key. The checks get
  the caller's environment without keys, tokens or home folder.
- `OLLAMA_BASE_URL`, a documented Hermes setting, points the provider the live tests name at the
  scripted model on loopback. The proxy setting leads nowhere, which stops every request that honours it.
  It does not stop a direct connection. The dummy key is what keeps a real provider from answering.
- Herdr runs as a server of its own in the lab's home folder.

## The scripted model

[`model.py`](model.py) answers the prompts of the checks from rules. It works answers out from the
conversation it is sent, so a lost history or tool result still fails a check. When a check asks
something new, the run ends with `the script had no answer` and the prompt: add a rule to `script`
and a test. Every request is in `logs/model.jsonl`.

## What it does not run

- `smoke-phase2b`, `smoke-phase3`, `smoke-phase4a`, `smoke-phase4b` and `smoke-phase5` compare the
  screen with texts of one named provider and model. A script under that name would prove nothing
  about them, so the lab refuses them.
- `live-remote` and `live-exact` need gateways an operator provides.
- The smoke suites run in the public Herdr, not in the `hc` terminal the release gate names. That Herdr
  shows no agent state for Talaria, so `smoke-phase2a` skips `pane-state`, and the lab names the skip.
