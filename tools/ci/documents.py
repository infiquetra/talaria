"""The tests that read documents. A pull request that changes only documents runs just these.

Usage:
  documents.py filter               print the nextest filter that selects them
  documents.py run [argument]...    run them, with more arguments for nextest
  documents.py check <build.json>   fail when the build embeds a document
  documents.py watch <command>...   run other tests, and fail when one of them reads a document

document-tests.txt names the tests, and change-scope.sh says what a document is. `check` and
`watch` belong to the full run on Linux. They keep both lists true: a pull request that adds a
test which reads documents, or code which embeds one, is red until the list says so.

`watch` sees a document that is opened, a folder of documents that is listed, and the opening
of Git's index, which is where Git's file list comes from. It does not see a test that only
asks whether a document exists.
"""

import ctypes
import json
import os
import re
import select
import struct
import subprocess
import sys
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
LIST = HERE / "document-tests.txt"
IN_OPEN = 0x20
IN_Q_OVERFLOW = 0x4000
EMBEDS = re.compile(r'include_(?:str|bytes)!\(\s*"([^"]+\.md)"\s*,?\s*\)')


def listed_tests() -> list[str]:
    lines = LIST.read_text().splitlines()
    return [line for line in lines if line and not line.startswith("#")]


def expression(tests: list[str]) -> str:
    """One filter for all of them, grouped by test binary."""
    binaries: dict[str, list[str]] = {}
    for test in tests:
        binary, name = test.split(" ")
        binaries.setdefault(binary, []).append(f"test(={name})")
    return " | ".join(
        f"(binary_id(={binary}) & ({' | '.join(names)}))" for binary, names in binaries.items()
    )


def targets(tests: list[str]) -> list[str]:
    """The test programs to build. Without a name for each of them, everything is built."""
    names = {test.split(" ")[0].partition("::")[2] for test in tests}
    if any(not name or "/" in name for name in names):
        return []
    return [word for name in sorted(names) for word in ("--test", name)]


def documents(root: Path) -> set[str]:
    script = ["sh", str(HERE / "change-scope.sh"), "--documents"]
    found = set(subprocess.check_output(script, cwd=root, text=True).splitlines())
    if not found:
        raise SystemExit("documents: change-scope.sh names no document")
    return found


def missing_tests(suite: dict, tests: list[str]) -> list[str]:
    there = {
        f"{binary} {test}"
        for binary, about in suite["rust-suites"].items()
        for test in about["testcases"]
    }
    return sorted(set(tests) - there)


def run(arguments: list[str]) -> int:
    tests = listed_tests()
    # The whole workspace, so that dependencies keep the features main has cached them with.
    build = ["--workspace", *targets(tests)]
    command = ["cargo", "nextest", "list", *build, "--message-format", "json"]
    suite = json.loads(subprocess.check_output(command))
    if not tests or (gone := missing_tests(suite, tests)):
        gone = gone if tests else ["the list is empty"]
        print("\n".join([f"{LIST.name}: not in the suite:", *gone]), file=sys.stderr)
        return 1
    command = ["cargo", "nextest", "run", *build, "-E", expression(tests), *arguments]
    return subprocess.run(command, check=False).returncode


def dependency_files(build: str) -> set[Path]:
    """What Cargo and rustc wrote about the sources of each part of this build."""
    found = set()
    for line in build.splitlines():
        message = json.loads(line) if line.startswith("{") else {}
        for name in message.get("filenames", []):
            path = Path(name)
            stem = path.stem.removeprefix("lib") if path.suffix else path.name
            found.add(path.with_name(f"{stem}.d"))
        if message.get("reason") == "build-script-executed":
            found.add(Path(message["out_dir"]).parent / "output")
    return {path for path in found if path.is_file()}


def embedded(root: Path, build: str) -> set[str]:
    """Every file of the repository that the build read, as far as Cargo knows, plus the pages
    that sources name in include_str!, in case this build left that code out."""
    root = root.resolve()
    found = set()
    for file in dependency_files(build):
        text = file.read_text(errors="replace").replace("cargo:rerun-if-changed=", " ")
        for word in text.split():
            found.add(os.path.relpath(os.path.normpath(root / word.rstrip(":")), root))
    sources = subprocess.check_output(["git", "ls-files", "*.rs"], cwd=root, text=True)
    for source in sources.splitlines():
        text = (root / source).read_text(errors="replace")
        for page in EMBEDS.findall(text):
            found.add(os.path.normpath(Path(source).parent / page))
    return found


def documents_read(root: Path, build: str) -> list[str]:
    read = embedded(root, build)
    # A build script may name a whole folder.
    return sorted(
        page
        for page in documents(root)
        if page in read or any(str(folder) in read for folder in Path(page).parents)
    )


def check(build_file: str) -> int:
    root = Path.cwd()
    build = Path(build_file).read_text()
    if not dependency_files(build):
        print("documents: the build names no sources", file=sys.stderr)
        return 1
    if wrong := documents_read(root, build):
        print("The build reads these pages, so change-scope.sh must not call them documents:")
        print("\n".join(wrong))
        return 1
    return 0


class Watch:
    """Notes which documents are opened. Linux only, through inotify."""

    def __init__(self, root: Path):
        self.opened: set[str] = set()
        self.names: dict[int, str] = {}
        self.pages = documents(root)
        self.libc = ctypes.CDLL(None, use_errno=True)
        self.inotify = self.libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
        if self.inotify < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        folders = {str(up) for page in self.pages for up in Path(page).parents} - {"."}
        for path in sorted(folders | {page for page in self.pages if "/" not in page}):
            self.add(root, path)
        command = ["git", "rev-parse", "--git-path", "index"]
        index = subprocess.check_output(command, cwd=root, text=True).strip()
        self.git = str(Path(index).parent)
        self.add(root, self.git)
        self.stop, self.stopped = os.pipe()
        self.thread = threading.Thread(target=self.follow)
        self.thread.start()

    def add(self, root: Path, path: str) -> None:
        number = self.libc.inotify_add_watch(self.inotify, os.fsencode(root / path), IN_OPEN)
        if number < 0:
            raise OSError(ctypes.get_errno(), "inotify_add_watch", path)
        self.names[number] = path

    def follow(self) -> None:
        while True:
            ready, _, _ = select.select([self.inotify, self.stop], [], [])
            if self.inotify in ready:
                self.note(os.read(self.inotify, 1 << 16))
            elif ready:
                return

    def note(self, data: bytes) -> None:
        at = 0
        while at < len(data):
            number, mask, _, length = struct.unpack_from("iIII", data, at)
            name = os.fsdecode(data[at + 16 : at + 16 + length].rstrip(b"\0"))
            at += 16 + length
            place = self.names.get(number, "")
            path = f"{place}/{name}" if name else place
            if mask & IN_Q_OVERFLOW:
                self.opened.add("(too much at once, some of it was missed)")
            elif place == self.git:
                if name == "index":
                    self.opened.add("Git's file list")
            elif path in self.pages or path in self.names.values():
                self.opened.add(path)

    def close(self) -> set[str]:
        os.close(self.stopped)
        self.thread.join()
        os.close(self.stop)
        os.close(self.inotify)
        return self.opened


def watch(command: list[str]) -> int:
    watching = Watch(Path.cwd())
    try:
        code = subprocess.run(command, check=False).returncode
    finally:
        opened = watching.close()
    if opened:
        print(f"A test that is not in {LIST.name} read these:", file=sys.stderr)
        print("\n".join(sorted(opened)[:50]), file=sys.stderr)
        print("Find the test and add it to the list.", file=sys.stderr)
    return code or int(bool(opened))


def main(words: list[str]) -> int:
    match words:
        case ["filter"]:
            print(expression(listed_tests()))
            return 0
        case ["run", *arguments]:
            return run(arguments)
        case ["check", build]:
            return check(build)
        case ["watch", _, *_]:
            return watch(words[1:])
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
