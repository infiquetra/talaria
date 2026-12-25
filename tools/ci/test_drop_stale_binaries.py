"""Only programs the current build confirmed may stay where the coverage report looks."""

import json
import os
import tempfile
import unittest
from pathlib import Path

import drop_stale_binaries as drop


class DropStaleBinariesTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.debug = Path(self.temp.name).resolve() / "target/debug"

    def program(self, name: str, mode: int = 0o755) -> Path:
        path = self.debug / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(name)
        path.chmod(mode)
        return path

    def message(self, *files: Path, executable: Path | None = None) -> str:
        return json.dumps({
            "reason": "compiler-artifact",
            "filenames": [str(path) for path in files],
            "executable": str(executable) if executable else None,
        })

    def test_programs_of_this_build_stay_and_the_rest_go(self) -> None:
        test = self.program("deps/integration-0123456789abcdef")
        gone = self.program("deps/removed_suite-0123456789abcdef")
        variant = self.program("examples/mock-fedcba9876543210")
        removed = drop.drop(self.debug, [self.message(test, executable=test)])
        self.assertEqual(removed, sorted([gone, variant]))
        self.assertTrue(test.exists())
        self.assertFalse(gone.exists() or variant.exists())

    def test_the_hashed_twin_of_a_named_program_stays(self) -> None:
        # Cargo reports target/debug/talaria. The same file is linked in deps under its hash.
        named = self.program("talaria")
        twin = self.debug / "deps/talaria-0123456789abcdef"
        twin.parent.mkdir(parents=True)
        os.link(named, twin)
        self.assertEqual(drop.drop(self.debug, [self.message(named, executable=named)]), [])
        self.assertTrue(twin.exists())

    def test_libraries_data_and_build_scripts_are_left_alone(self) -> None:
        test = self.program("deps/a-0123456789abcdef")
        kept = [
            self.program("deps/liba-0123456789abcdef.rlib", 0o644),
            self.program("deps/a-0123456789abcdef.d", 0o644),
            self.program("deps/libmacro-0123456789abcdef.so"),
            self.program("deps/libmacro-0123456789abcdef.dylib"),
            self.program("build/ring-0123456789abcdef/build-script-build"),
            self.program(".fingerprint/a-0123456789abcdef/dep", 0o644),
        ]
        drop.drop(self.debug, [self.message(test, executable=test)])
        self.assertTrue(all(path.exists() for path in kept))

    def test_other_messages_are_ignored(self) -> None:
        test = self.program("deps/a-0123456789abcdef")
        lines = ["", "not json", '{"reason": "build-finished", "success": true}', self.message(test, executable=test)]
        self.assertEqual(drop.drop(self.debug, lines), [])

    def test_a_build_that_reports_no_program_is_an_error(self) -> None:
        kept = self.program("deps/a-0123456789abcdef")
        for lines in ([], ['{"reason": "build-finished", "success": true}'], [self.message(kept)]):
            with self.subTest(lines=lines), self.assertRaises(ValueError):
                drop.drop(self.debug, lines)
        self.assertTrue(kept.exists())

    def test_a_reported_program_that_is_missing_is_an_error(self) -> None:
        self.program("deps/a-0123456789abcdef")
        missing = self.debug / "deps/b-0123456789abcdef"
        with self.assertRaises(ValueError):
            drop.drop(self.debug, [self.message(missing, executable=missing)])


if __name__ == "__main__":
    unittest.main()
