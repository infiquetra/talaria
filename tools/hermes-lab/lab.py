"""Run Talaria's live checks against stock Hermes at a release, with a scripted model behind it.

Everything the lab starts lives in one folder per release: the Hermes source at the tag, its
Python environment, a home folder of its own and the logs. No real credential goes in, and the
gateway gets a proxy address that leads nowhere. That stops every request that honours the proxy
setting. It does not stop a direct connection. A lab pass is feedback for a developer. It is not release
evidence and never an operator check.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Dict, List, NamedTuple, Optional

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))

import model  # noqa: E402

REPO_URL = "https://github.com/NousResearch/hermes-agent"
GATES = ROOT / "tools" / "release" / "gates.tsv"
FLOOR = (0, 23, 0)
PROFILE = "fixture"
START_LIMIT = 120
STOP_LIMIT = 45
# A socket path holds about 104 bytes on macOS and 108 on Linux.
SOCKET_PATH_LIMIT = 100
DEFAULT_CHECKS = ("smoke-phase1", "smoke-phase2a", "live-tests")
# These suites compare the screen with texts recorded from one named provider and model, so an
# answer from a script says nothing about them.
NEEDS_REAL_MODEL = ("smoke-phase2b", "smoke-phase3", "smoke-phase4a", "smoke-phase4b", "smoke-phase5")
# The public Herdr shows no agent state for Talaria, so this suite skips its `pane-state` step.
# The smoke tool then exits with 3, and the lab says what was skipped.
MAY_SKIP = ("smoke-phase2a",)
SKIPPED = 3
# Three panes side by side have to be over 100 columns each.
HERDR_CONFIG = "onboarding = false\n[server]\nheadless_cols = 440\nheadless_rows = 70\n"
# What a check may see of the caller's environment. Keys and tokens never pass.
PASSED_THROUGH = (
    "PATH", "LANG", "LC_ALL", "USER", "LOGNAME", "TMPDIR", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS",
    "RUSTUP_TOOLCHAIN", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy",
    "no_proxy", "SSL_CERT_FILE", "CARGO_HTTP_CAINFO",
)


class LabError(Exception):
    pass


class Gate(NamedTuple):
    name: str
    kind: str
    command: str


def parse_tag(tag: str) -> tuple:
    """The version of a stable release tag. Dated and pre-release tags are refused."""
    found = re.fullmatch(r"v(\d{1,3})\.(\d+)\.(\d+)", tag)
    if not found:
        raise LabError("{} is not a stable Hermes release tag such as v1.1.1".format(tag))
    version = tuple(int(part) for part in found.groups())
    if version < FLOOR:
        raise LabError("{} is older than v{}.{}.{}, the oldest release Talaria supports".format(tag, *FLOOR))
    return version


def newest_tag(listing: str) -> str:
    """The newest stable tag in the output of `git ls-remote --tags`."""
    best = None
    for name in re.findall(r"refs/tags/(\S+?)(?:\^\{\})?$", listing, re.MULTILINE):
        try:
            version = parse_tag(name)
        except LabError:
            continue
        best = max(best or (version, name), (version, name))
    if best is None:
        raise LabError("no stable Hermes release tag was found")
    return best[1]


def read_gates(text: str) -> Dict[str, Gate]:
    gates = {}
    for line in text.splitlines():
        if line and not line.startswith("#"):
            name, _required, kind, command = line.split("\t", 3)
            gates[name] = Gate(name, kind, command)
    return gates


def lab_command(gate: Gate) -> str:
    """The gate's own command, with two changes: the smoke suites run in the public Herdr instead
    of `hc`, and the tests go on after a failure, so that one run shows everything that broke."""
    if gate.name in NEEDS_REAL_MODEL:
        raise LabError("{} compares the screen with texts of one named provider and model; "
                       "a scripted model cannot stand in for it".format(gate.name))
    if gate.kind not in ("live", "operator") or gate.name in ("live-remote", "live-exact"):
        raise LabError("{} is not a check the lab runs".format(gate.name))
    if not gate.name.startswith("smoke-"):
        return gate.command.replace("cargo test ", "cargo test --no-fail-fast ")
    if gate.command.count("TALARIA_SMOKE_TERMINAL=hc ") != 1:
        raise LabError("{} no longer names its terminal the way the lab expects".format(gate.name))
    command = gate.command.replace("TALARIA_SMOKE_TERMINAL=hc ", "TALARIA_SMOKE_TERMINAL=herdr ")
    if gate.name in MAY_SKIP:
        command = command.replace("TALARIA_LIVE_REQUIRE=1 ", "")
    return command


def run(args: List[str], **options) -> str:
    try:
        done = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, **options)
    except FileNotFoundError:
        raise LabError("{} is not installed".format(args[0])) from None
    if done.returncode:
        raise LabError("{} failed: {}".format(" ".join(args[:3]), (done.stderr or done.stdout).strip()[-600:]))
    return done.stdout


def started_at(pid: int) -> Optional[str]:
    """When the process started, so that a reused process id is never taken for ours."""
    shown = subprocess.run(["ps", "-o", "stat=,lstart=", "-p", str(pid)], stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL, text=True).stdout.strip()
    if not shown or shown.startswith("Z"):
        return None
    return shown.split(None, 1)[1]


class Lab:
    def __init__(self, base: Path, tag: str):
        parse_tag(tag)
        self.tag = tag
        self.dir = base / tag
        self.source = self.dir / "source"
        self.venv = self.dir / "venv"
        self.home = self.dir / "home"
        self.hermes_home = self.dir / "hermes"
        self.logs = self.dir / "logs"
        self.state = self.dir / "running.json"
        longest = self.home / ".config/herdr/herdr-client.sock"
        if len(os.fsencode(str(longest))) > SOCKET_PATH_LIMIT:
            raise LabError("{} is too long for a socket path; pass a shorter --dir".format(self.dir))

    # -- preparing ---------------------------------------------------------------------------

    def prepare(self) -> None:
        for folder in (self.dir, self.home, self.hermes_home, self.logs):
            folder.mkdir(parents=True, exist_ok=True)
            folder.chmod(0o700)
        if not self.source.exists():
            print("lab: fetching Hermes {}".format(self.tag), flush=True)
            partial = self.dir / "source.partial"
            shutil.rmtree(partial, ignore_errors=True)
            run(["git", "-c", "advice.detachedHead=false", "clone", "-q", "--depth", "1", "--branch", self.tag,
                 REPO_URL, str(partial)])
            partial.rename(self.source)
        self.require_stock()
        if not (self.venv / "ready").exists():
            print("lab: installing Hermes {} from its lock file".format(self.tag), flush=True)
            run(["uv", "sync", "--frozen", "--no-dev"], cwd=self.source,
                env={**os.environ, "UV_PROJECT_ENVIRONMENT": str(self.venv)})
            (self.venv / "ready").touch()
        if not (self.hermes_home / "profiles" / PROFILE).exists():
            run(["hermes", "profile", "create", PROFILE, "--no-alias"], env=self.gateway_env(), cwd=self.home)

    def require_stock(self) -> None:
        """The source must be exactly the tag: the lab tests stock Hermes, never a patched one."""
        git = ["git", "-C", str(self.source)]
        head = run(git + ["rev-parse", "HEAD"]).strip()
        wanted = run(git + ["rev-parse", self.tag + "^{commit}"]).strip()
        if head != wanted or run(git + ["status", "--porcelain", "--untracked-files=no"]).strip():
            raise LabError("{} is not an unchanged Hermes {}; delete it and start again".format(self.source, self.tag))

    def gateway_env(self) -> Dict[str, str]:
        """A clean environment. Nothing answers at the proxy address, so a request that honours the
        setting fails. A direct connection is not stopped."""
        return {
            "HOME": str(self.home), "HERMES_HOME": str(self.hermes_home),
            "PATH": os.pathsep.join([str(self.venv / "bin"), "/usr/local/bin", "/usr/bin", "/bin"]),
            "USER": os.environ.get("USER") or "talaria-lab", "LANG": os.environ.get("LANG") or "C.UTF-8",
            "TMPDIR": tempfile.gettempdir(), "SHELL": "/bin/sh", "TERM": "xterm-256color",
            "HTTPS_PROXY": "http://127.0.0.1:9", "HTTP_PROXY": "http://127.0.0.1:9",
            "NO_PROXY": "127.0.0.1,localhost", "HERMES_DISABLE_LAZY_INSTALLS": "1",
        }

    def configure(self, base_url: str) -> None:
        """Point the provider the live checks name at the scripted model. The key is a dummy."""
        config = ("model:\n  provider: ollama-cloud\n  default: {}\n"
                  "approvals:\n  mode: manual\n").format(model.MODEL)
        secrets = "OLLAMA_API_KEY=lab-dummy-key-not-a-secret\nOLLAMA_BASE_URL={}\n".format(base_url)
        for folder in (self.hermes_home, self.hermes_home / "profiles" / PROFILE):
            (folder / "config.yaml").write_text(config, encoding="utf-8")
            env_file = folder / ".env"
            env_file.write_text(secrets, encoding="utf-8")
            env_file.chmod(0o600)

    # -- processes ---------------------------------------------------------------------------

    def running(self) -> dict:
        try:
            rows = json.loads(self.state.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}
        return {name: row for name, row in rows.items() if started_at(row["pid"]) == row["started"]}

    def spawn(self, name: str, args: List[str], env: Dict[str, str]) -> subprocess.Popen:
        with (self.logs / (name + ".log")).open("wb") as log:
            child = subprocess.Popen(args, env=env, cwd=self.home, stdin=subprocess.DEVNULL, stdout=log,
                                     stderr=subprocess.STDOUT, start_new_session=True)
        rows = self.running()
        rows[name] = {"pid": child.pid, "started": started_at(child.pid)}
        self.state.write_text(json.dumps(rows), encoding="utf-8")
        return child

    def wait_for(self, what: str, child: subprocess.Popen, ready, limit: float = START_LIMIT):
        until = time.monotonic() + limit
        while time.monotonic() < until:
            value = ready()
            if value:
                return value
            if child.poll() is not None:
                break
            time.sleep(0.2)
        log = (self.logs / (what + ".log")).read_text(encoding="utf-8", errors="replace")
        raise LabError("the {} did not start: {}".format(what, log.strip()[-800:]))

    def identify(self) -> Optional[dict]:
        """What the gateway says about itself, or None while it is not ready to serve the profile."""
        try:
            with socket.socket(socket.AF_UNIX) as link:
                link.settimeout(5)
                link.connect(str(self.hermes_home / "gateway.sock"))
                link.sendall(b'{"protocol":1,"verb":"identify","id":1}\n')
                answer = link.makefile("rb").readline()
            result = json.loads(answer).get("result") or {}
        except (OSError, ValueError):
            return None
        served = [Path(row["home"]).name for row in result.get("served_profiles") or []]
        return result if result.get("state") == "ready" and PROFILE in served else None

    def start(self) -> dict:
        if self.running():
            identity = self.identify()
            if identity:
                return identity
            self.stop()
        self.prepare()
        try:
            log = self.logs / "model.jsonl"
            log.unlink(missing_ok=True)
            child = self.spawn("model", [sys.executable, "-I", str(HERE / "model.py"), str(log)], self.gateway_env())
            output = self.logs / "model.log"
            self.configure(self.wait_for("model", child, lambda: output.read_text().strip()))
            child = self.spawn("gateway", ["hermes", "gateway", "run"], self.gateway_env())
            identity = self.wait_for("gateway", child, self.identify)
            commit = run(["git", "-C", str(self.source), "rev-parse", "HEAD"]).strip()
            if identity.get("code_sha") != commit:
                raise LabError("the gateway runs {}, not {} {}".format(identity.get("code_sha"), self.tag, commit))
        except BaseException:
            self.stop()
            raise
        return identity

    def stop(self) -> List[str]:
        """Stop what this lab started, and nothing else."""
        rows = self.running()
        for name in ("herdr", "gateway", "model"):
            if name not in rows:
                continue
            pid = rows[name]["pid"]
            for sign in (signal.SIGTERM, signal.SIGKILL):
                try:
                    os.killpg(pid, sign)
                except ProcessLookupError:
                    break
                until = time.monotonic() + (STOP_LIMIT if sign == signal.SIGTERM else 5)
                while time.monotonic() < until and started_at(pid) == rows[name]["started"]:
                    time.sleep(0.1)
                if started_at(pid) != rows[name]["started"]:
                    break
        self.state.unlink(missing_ok=True)
        return list(rows)

    # -- checks ------------------------------------------------------------------------------

    def herdr(self, *args: str) -> dict:
        return json.loads(run(["herdr", *args], env=self.check_env(), cwd=self.home) or "{}")

    def herdr_workspace(self) -> str:
        """A Herdr server of the lab's own, apart from any the developer uses."""
        if "herdr" not in self.running():
            if not shutil.which("herdr"):
                raise LabError("the smoke checks need herdr on PATH (https://herdr.dev)")
            folder = self.home / ".config/herdr"
            folder.mkdir(parents=True, exist_ok=True)
            # Nobody looks at this Herdr, so it needs a size of its own that fits the longest screens.
            (folder / "config.toml").write_text(HERDR_CONFIG, encoding="utf-8")
            child = self.spawn("herdr", ["herdr", "server"], self.check_env())
            sock = folder / "herdr.sock"
            self.wait_for("herdr", child, sock.exists)
        made = self.herdr("workspace", "create", "--cwd", str(self.home), "--label", "lab", "--no-focus")
        return made["result"]["workspace"]["workspace_id"]

    def check_env(self) -> Dict[str, str]:
        env = {name: os.environ[name] for name in PASSED_THROUGH if name in os.environ}
        real_home = Path.home()
        env.update({
            "HOME": str(self.home), "HERMES_HOME": str(self.hermes_home), "SHELL": "/bin/sh",
            "USER": env.get("USER") or "talaria-lab", "TERM": "xterm-256color",
            "CARGO_HOME": os.environ.get("CARGO_HOME") or str(real_home / ".cargo"),
            "RUSTUP_HOME": os.environ.get("RUSTUP_HOME") or str(real_home / ".rustup"),
            "TALARIA_LIVE_PROFILE": PROFILE,
        })
        return env

    def check(self, gate: Gate) -> bool:
        command = lab_command(gate)
        env = self.check_env()
        if gate.name.startswith("smoke-"):
            env.update({"HERDR_ENV": "1", "HERDR_WORKSPACE_ID": self.herdr_workspace()})
        log = self.logs / (gate.name + ".log")
        print("lab: {} ...".format(gate.name), flush=True)
        begun = time.monotonic()
        with log.open("wb") as out:
            code = subprocess.run(["sh", "-c", command], cwd=ROOT, env=env, stdin=subprocess.DEVNULL,
                                  stdout=out, stderr=subprocess.STDOUT).returncode
        skipped = gate.name in MAY_SKIP and code == SKIPPED
        print("lab: {} {} in {:.0f} s ({})".format(
            gate.name, "PASS with a skip" if skipped else "PASS" if code == 0 else "FAIL", time.monotonic() - begun, log), flush=True)
        if skipped:
            for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.startswith("SKIP"):
                    print("lab:   " + line)
        return code == 0 or skipped


def resolve(tag: str) -> str:
    if tag != "latest":
        return tag
    return newest_tag(run(["git", "ls-remote", "--tags", REPO_URL]))


def default_dir() -> Path:
    return Path(os.environ.get("TALARIA_LAB_DIR") or Path.home() / ".cache/talaria-lab")


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("command", choices=("start", "run", "status", "stop"))
    parser.add_argument("--tag", required=True, help="a stable Hermes release tag, or latest")
    parser.add_argument("--dir", type=Path, default=None, help="where the lab keeps its releases")
    parser.add_argument("--only", action="append", default=None, metavar="CHECK",
                        help="a check of tools/release/gates.tsv; repeat for more (default: {})".format(", ".join(DEFAULT_CHECKS)))
    options = parser.parse_args(argv)
    try:
        lab = Lab((options.dir or default_dir()).expanduser().absolute(), resolve(options.tag))
        if options.command == "stop":
            print("lab: stopped {}".format(", ".join(lab.stop()) or "nothing"))
            return 0
        if options.command == "status":
            identity = lab.identify() if lab.running() else None
            print("lab: {} {}".format(lab.tag, "runs, HERMES_HOME={}".format(lab.hermes_home) if identity else "is not running"))
            return 0 if identity else 1
        gates = read_gates(GATES.read_text(encoding="utf-8"))
        chosen = options.only or list(DEFAULT_CHECKS)
        unknown = [name for name in chosen if name not in gates]
        if unknown:
            raise LabError("no such check: {}".format(", ".join(unknown)))
        for name in chosen:
            lab_command(gates[name])
        was_running = bool(lab.running())
        identity = lab.start()
        print("lab: Hermes {} ({}) is ready, HERMES_HOME={}".format(identity["code_version"], identity["code_sha"][:8], lab.hermes_home), flush=True)
        if options.command == "start":
            return 0
        try:
            passed = [lab.check(gates[name]) for name in chosen]
        finally:
            if not was_running:
                lab.stop()
        for row in model.unscripted(lab.logs / "model.jsonl"):
            print("lab: the script had no answer ({}): {}".format(row["rule"], row["ask"][:120].replace("\n", " ")))
        print("LAB_RESULT: {} (feedback only, not release evidence)".format("PASS" if all(passed) else "FAIL"))
        return 0 if all(passed) else 1
    except LabError as error:
        print("lab: {}".format(error), file=sys.stderr)
        return 2


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    raise SystemExit(main())
