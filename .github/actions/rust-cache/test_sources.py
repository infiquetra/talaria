"""A restored build may reuse an object only while every source it was built from is unchanged."""

import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

import sources

OLD = 1_700_000_000_000_000_000
OLDER = OLD - 10_000_000_000


class SourceAgeTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.git("init", "-q")
        for name in ("a.rs", "b.rs", "dir/c d.rs"):
            path = self.root / name
            path.parent.mkdir(exist_ok=True)
            path.write_text(name)
        self.git("add", "-A")
        self.build = self.root / "target/debug"
        self.build.mkdir(parents=True)

    def git(self, *args: str) -> None:
        subprocess.run(["git", "-C", str(self.root), *args], check=True)

    def age(self, name: str, ns: int) -> None:
        os.utime(self.root / name, ns=(ns, ns))

    def mtime(self, name: str) -> int:
        return (self.root / name).stat().st_mtime_ns

    def checkout_again(self) -> int:
        """A new job: every file looks new."""
        now = time.time_ns()
        for name in ("a.rs", "b.rs", "dir/c d.rs"):
            self.age(name, now)
        return now

    def record(self) -> None:
        self.age("a.rs", OLD)
        self.age("b.rs", OLDER)
        self.age("dir/c d.rs", OLD)
        sources.record(self.root, self.build)

    def test_unchanged_files_get_their_own_recorded_time_back(self) -> None:
        self.record()
        self.checkout_again()
        self.assertEqual(sources.apply(self.root, self.build), 3)
        self.assertEqual(self.mtime("a.rs"), OLD)
        self.assertEqual(self.mtime("b.rs"), OLDER)
        self.assertEqual(self.mtime("dir/c d.rs"), OLD)

    def test_a_changed_or_added_file_stays_new(self) -> None:
        self.record()
        (self.root / "a.rs").write_text("changed")
        (self.root / "new.rs").write_text("new")
        self.git("add", "-A")
        now = self.checkout_again()
        self.assertEqual(sources.apply(self.root, self.build), 2)
        self.assertEqual(self.mtime("a.rs"), now)
        self.assertGreater(self.mtime("new.rs"), OLD)

    def test_content_that_differs_from_the_index_stays_new(self) -> None:
        self.record()
        (self.root / "a.rs").write_text("edited but not staged")
        now = self.checkout_again()
        sources.apply(self.root, self.build)
        self.assertEqual(self.mtime("a.rs"), now)

    def test_a_changed_mode_stays_new(self) -> None:
        self.record()
        (self.root / "a.rs").chmod(0o755)
        self.git("add", "-A")
        now = self.checkout_again()
        sources.apply(self.root, self.build)
        self.assertEqual(self.mtime("a.rs"), now)

    def test_a_missing_or_damaged_record_changes_nothing(self) -> None:
        for text in (None, "", "{", "[]", '{"version": 0, "files": {}}',
                     '{"version": 1, "files": {"a.rs": ["x"]}}',
                     '{"version": 1, "files": {"a.rs": 5}}'):
            with self.subTest(text=text):
                record = self.build / sources.RECORD
                record.unlink(missing_ok=True)
                if text is not None:
                    record.write_text(text)
                now = self.checkout_again()
                self.assertEqual(sources.apply(self.root, self.build), 0)
                self.assertEqual(self.mtime("a.rs"), now)

    def test_a_recorded_time_in_the_future_is_ignored(self) -> None:
        self.age("a.rs", time.time_ns() + 3_600_000_000_000)
        sources.record(self.root, self.build)
        now = self.checkout_again()
        sources.apply(self.root, self.build)
        self.assertEqual(self.mtime("a.rs"), now)

    def test_symbolic_links_are_left_alone(self) -> None:
        (self.root / "link.rs").symlink_to("a.rs")
        self.git("add", "-A")
        self.record()
        self.assertNotIn("link.rs", json.loads((self.build / sources.RECORD).read_text())["files"])

    def test_a_reused_object_is_rebuilt_when_a_later_commit_changed_its_source(self) -> None:
        """The record keeps when each source last changed, not one age for all of them."""
        self.record()
        built = OLD + 1
        (self.root / "a.rs").write_text("second commit")
        self.git("add", "-A")
        changed = self.checkout_again()
        sources.apply(self.root, self.build)
        sources.record(self.root, self.build)  # saved without rebuilding the object
        self.checkout_again()
        sources.apply(self.root, self.build)
        self.assertEqual(self.mtime("a.rs"), changed)
        self.assertGreater(self.mtime("a.rs"), built)
        self.assertLess(self.mtime("b.rs"), built)


if __name__ == "__main__":
    unittest.main()
