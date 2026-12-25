"""Remove restored programs that the current build did not confirm.

Usage: cargo test --workspace --no-run --message-format=json-render-diagnostics | drop_stale_binaries.py <debug directory>

The coverage report reads every program under the build directory. A restored directory can
hold a program whose test target was deleted, or a variant that only some test builds for
itself. Cargo does not look at those, so they may come from older sources, and the report would
count lines that no longer exist. Cargo lists every program of the current build, reused or
not. The rest are removed here, and a test that needs one builds it again.
"""

import json
import os
import sys
from collections.abc import Iterable
from pathlib import Path

LIBRARIES = {".so", ".dylib"}


def identity(path: Path) -> tuple[int, int]:
    about = path.stat()
    return about.st_dev, about.st_ino


def drop(debug: Path, messages: Iterable[str]) -> list[Path]:
    current = set()
    for line in messages:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if not isinstance(message, dict) or message.get("reason") != "compiler-artifact":
            continue
        if message.get("executable"):
            path = Path(message["executable"])
            if not path.is_file():
                raise ValueError(f"the build reports a program that is missing: {path.name}")
            # Cargo links one file under two names, so compare files and not names.
            current.add(identity(path))
    if not current:
        raise ValueError("the build reported no program")
    removed = []
    for folder in (debug, debug / "deps", debug / "examples"):
        for path in sorted(folder.iterdir()) if folder.is_dir() else ():
            if (
                path.is_file()
                and not path.is_symlink()
                and os.access(path, os.X_OK)
                and path.suffix not in LIBRARIES
                and identity(path) not in current
            ):
                removed.append(path)
    for path in removed:
        path.unlink()
    return sorted(removed)


def main() -> int:
    try:
        removed = drop(Path(sys.argv[1]), sys.stdin)
    except (OSError, ValueError) as error:
        print(f"stale programs: {error}", file=sys.stderr)
        return 1
    print(f"removed {len(removed)} programs that this build did not confirm")
    return 0


if __name__ == "__main__":
    sys.exit(main())
