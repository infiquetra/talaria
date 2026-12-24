"""Give unchanged sources their recorded times back, so Cargo can reuse a restored build.

A checkout writes every file with the current time, so Cargo takes every source for newer
than the restored objects and compiles the whole workspace again. The build directory
therefore carries a record of each tracked file: its mode, its content and its time in the
job that built the objects. A file whose mode and content are the same gets that time back.
Every other file keeps the current time and is compiled again, and so is everything that
depends on it.

The recorded time is the file's own, never one age for all files. An object that an earlier
job left behind without rebuilding is then still older than a source that changed after it.
"""

import argparse
import json
import os
import subprocess
import time
from pathlib import Path

RECORD = ".talaria-sources.json"
VERSION = 1


def tracked(root: Path) -> dict[str, str]:
    """Mode and content of each regular tracked file that matches the index."""

    def git(*args: str) -> list[str]:
        output = subprocess.check_output(["git", "-C", str(root), *args])
        return [os.fsdecode(line) for line in output.split(b"\0") if line]

    subprocess.run(
        ["git", "-C", str(root), "update-index", "-q", "--refresh"],
        check=False,
        stdout=subprocess.DEVNULL,
    )
    edited = set(git("diff-files", "--name-only", "-z"))
    files = {}
    for line in git("ls-files", "-s", "-z"):
        about, path = line.split("\t", 1)
        mode, content, stage = about.split(" ")
        if mode.startswith("100") and stage == "0" and path not in edited:
            files[path] = f"{mode} {content}"
    return files


def record(root: Path, build: Path) -> int:
    files = {
        path: [identity, os.stat(root / path).st_mtime_ns]
        for path, identity in tracked(root).items()
    }
    build.mkdir(parents=True, exist_ok=True)
    (build / RECORD).write_text(json.dumps({"version": VERSION, "files": files}))
    return len(files)


def read(path: Path) -> dict[str, list]:
    """The recorded files, or nothing when any part of the record is not as written."""
    try:
        value = json.loads(path.read_text())
        files = value["files"]
        if value["version"] != VERSION:
            return {}
        for identity, when in files.values():
            if not isinstance(identity, str) or type(when) is not int or when <= 0:
                return {}
    except (OSError, ValueError, TypeError, KeyError, AttributeError):
        return {}
    return files


def apply(root: Path, build: Path) -> int:
    recorded = read(build / RECORD)
    now = time.time_ns()
    kept = 0
    for path, identity in tracked(root).items():
        same, when = recorded.get(path, (None, 0))
        if same == identity and when < now:
            os.utime(root / path, ns=(when, when))
            kept += 1
    return kept


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", help="restored build directory, relative to the checkout")
    args = parser.parse_args()
    root = Path.cwd()
    build = root / args.build
    print(f"{apply(root, build)} unchanged sources keep their recorded time")
    # What this job goes on to build belongs to the times the files have from here on. A job
    # restores one build directory: a second one would need times of its own.
    record(root, build)


if __name__ == "__main__":
    main()
