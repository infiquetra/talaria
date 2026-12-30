import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import documents

SCOPE = HERE / "change-scope.sh"
PAGE = "docs/guide.md"
BUILD_READS = "docs/configuration.md"


class Repository(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.git("init", "-q", "-b", "main")
        for path in (PAGE, BUILD_READS, "README.md", "src/lib.rs"):
            self.write(path, "base\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "base")
        self.git("tag", "base")

    def git(self, *words: str) -> str:
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        names = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
        command = ["git", "-C", str(self.root), *names, *words]
        return subprocess.run(
            command, check=True, capture_output=True, text=True, env=env
        ).stdout

    def write(self, path: str, text: str) -> None:
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def scope(self, base: str = "base") -> str:
        """What the classifier says about everything since the base."""
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "change")
        result = subprocess.run(
            ["sh", str(SCOPE), base], cwd=self.root, check=True, capture_output=True, text=True
        )
        self.git("reset", "-q", "--hard", "base")
        return result.stdout


class ScopeTests(Repository):
    def test_changed_added_and_deleted_documents_need_only_their_tests(self) -> None:
        self.write(PAGE, "changed\n")
        self.write("docs/handoff/deep/new page.md", "new\n")
        self.write("platform-specs/a/b.md", "new\n")
        (self.root / "README.md").unlink()
        self.assertEqual(self.scope(), "documents_only=true\n")

    def test_only_the_checked_out_merges_first_parent_can_select_documents(self) -> None:
        self.git("checkout", "-q", "-b", "proposal")
        self.write(PAGE, "edited\n")
        self.git("commit", "-qam", "edit page")
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-ff", "-m", "candidate", "proposal")
        candidate = self.git("rev-parse", "HEAD").strip()
        self.git("checkout", "-q", "-b", "advanced", "base")
        self.write("src/lib.rs", "new base\n")
        self.git("commit", "-qam", "advance base")
        self.git("checkout", "-q", "--detach", candidate)
        for base, expected in (("base", "true"), ("advanced", "false")):
            with self.subTest(base=base):
                result = subprocess.run(
                    ["sh", str(SCOPE), base], cwd=self.root, check=True,
                    capture_output=True, text=True,
                )
                self.assertEqual(result.stdout, f"documents_only={expected}\n")

    def test_any_other_path_beside_a_document_runs_everything(self) -> None:
        for path in (
            "src/lib.rs",
            BUILD_READS,
            "docs/picture.png",
            "docs/guide.md.sh",
            "docs/fixtures/a.md",
            "docs/é.md",
            "docs/a\tb.md",
            "notes/docs/a.md",
            "docs.md",
            "crates/a/README.md",
            ".github/workflows/ci.yml",
            "tools/ci/change-scope.sh",
            "tools/ci/document-tests.txt",
            "llms.txt",
        ):
            with self.subTest(path=path):
                self.write(PAGE, "changed\n")
                self.write(path, "changed\n")
                self.assertEqual(self.scope(), "documents_only=false\n")

    def test_a_file_that_moves_in_or_out_of_the_documents_runs_everything(self) -> None:
        for source, target in (("src/lib.rs", "docs/lib.md"), (PAGE, "src/guide.md")):
            with self.subTest(source=source):
                self.git("mv", source, target)
                self.assertEqual(self.scope(), "documents_only=false\n")
        self.git("mv", PAGE, "docs/moved.md")
        self.assertEqual(self.scope(), "documents_only=true\n")

    def test_a_link_or_an_executable_file_runs_everything(self) -> None:
        (self.root / "docs/link.md").symlink_to("../src/lib.rs")
        self.assertEqual(self.scope(), "documents_only=false\n")
        (self.root / PAGE).unlink()
        (self.root / PAGE).symlink_to("../src/lib.rs")
        self.assertEqual(self.scope(), "documents_only=false\n")
        (self.root / PAGE).chmod(0o755)
        self.assertEqual(self.scope(), "documents_only=false\n")

    def test_no_change_and_an_unreadable_base_run_everything(self) -> None:
        self.assertEqual(self.scope(), "documents_only=false\n")
        for base in ("no-such-commit", ""):
            self.write(PAGE, "changed\n")
            self.assertEqual(self.scope(base), "documents_only=false\n")

    def test_the_listed_documents_are_the_ones_a_change_may_touch(self) -> None:
        self.assertEqual(documents.documents(self.root), {PAGE, "README.md"})


class ListTests(unittest.TestCase):
    def test_the_list_names_each_test_once_and_in_order(self) -> None:
        tests = documents.listed_tests()
        self.assertTrue(tests)
        self.assertEqual(tests, sorted(set(tests)))
        self.assertTrue(all(len(test.split(" ")) == 2 for test in tests))

    def test_the_filter_names_the_binary_and_the_exact_test(self) -> None:
        self.assertEqual(
            documents.expression(["a::docs one", "a::docs two", "b m::three"]),
            "(binary_id(=a::docs) & (test(=one) | test(=two))) | "
            "(binary_id(=b) & (test(=m::three)))",
        )

    def test_only_the_named_test_programs_are_built(self) -> None:
        self.assertEqual(
            documents.targets(["a::docs one", "b::docs x", "b::cli two"]),
            ["--test", "cli", "--test", "docs"],
        )
        # A unit test has no program with a name of its own here.
        self.assertEqual(documents.targets(["a::docs one", "a two"]), [])
        self.assertEqual(documents.targets(["a::bin/x one"]), [])

    def test_a_listed_test_that_is_gone_is_named(self) -> None:
        suite = {"rust-suites": {"a::docs": {"testcases": {"one": {}}}}}
        self.assertEqual(documents.missing_tests(suite, ["a::docs one"]), [])
        self.assertEqual(
            documents.missing_tests(suite, ["a::docs one", "b one"]), ["b one"]
        )


class EmbedTests(Repository):
    def build(self, *read: str) -> str:
        """Cargo's list for one crate that read these files."""
        deps = self.root / "target/debug/deps"
        self.write("target/debug/deps/a-1.d", f"{deps}/a-1: {' '.join(read)}\n")
        self.write("target/debug/deps/old-2.d", f"{deps}/old-2: {PAGE}\n")
        self.write("target/debug/build/a-3/output", "cargo:rerun-if-changed=src\n")
        return "\n".join(
            json.dumps(message)
            for message in (
                {"reason": "compiler-artifact", "filenames": [f"{deps}/liba-1.rlib"]},
                {
                    "reason": "build-script-executed",
                    "out_dir": str(self.root / "target/debug/build/a-3/out"),
                },
                {"reason": "build-finished", "success": True},
            )
        )

    def found(self, build: str) -> set[str]:
        return set(documents.documents_read(self.root, build))

    def test_a_page_the_compiler_read_is_found(self) -> None:
        self.assertEqual(self.found(self.build("src/lib.rs", BUILD_READS)), set())
        self.assertEqual(self.found(self.build("src/lib.rs", f"src/../{PAGE}")), {PAGE})
        self.assertEqual(self.found(self.build(f"{self.root}/{PAGE}")), {PAGE})

    def test_a_page_a_build_script_reads_is_found(self) -> None:
        build = self.build("src/lib.rs")
        for named in (PAGE, "docs"):
            self.write(
                "target/debug/build/a-3/output", f"cargo:rerun-if-changed={self.root}/{named}\n"
            )
            self.assertEqual(self.found(build), {PAGE})

    def test_a_page_named_in_code_this_build_left_out_is_found(self) -> None:
        self.write("src/lib.rs", f'#![cfg_attr(doctest, doc = include_str!("../{PAGE}"))]\n')
        self.assertEqual(self.found(self.build("src/lib.rs")), {PAGE})


@unittest.skipUnless(sys.platform == "linux", "inotify is Linux only")
class WatchTests(Repository):
    def watch(self, *command: str) -> tuple[int, str]:
        result = subprocess.run(
            [sys.executable, "-I", str(HERE / "documents.py"), "watch", *command],
            cwd=self.root, check=False, capture_output=True, text=True,
        )
        return result.returncode, result.stderr

    def test_reading_a_document_fails_and_names_it(self) -> None:
        for page in (PAGE, "README.md"):
            code, said = self.watch("sh", "-c", f"cat {page} > /dev/null; exit 0")
            self.assertEqual(code, 1)
            self.assertIn(page, said)

    def test_listing_a_folder_of_documents_or_the_tracked_files_fails(self) -> None:
        code, said = self.watch("ls", "docs")
        self.assertEqual(code, 1)
        self.assertIn("\ndocs\n", said)
        code, said = self.watch("git", "ls-files", "--", "*.lock")
        self.assertEqual(code, 1)
        self.assertIn("Git's file list", said)

    def test_other_files_may_be_read_and_the_result_is_kept(self) -> None:
        self.assertEqual(self.watch("cat", "src/lib.rs", BUILD_READS), (0, ""))
        self.assertEqual(self.watch("git", "rev-parse", "--show-toplevel"), (0, ""))
        self.assertEqual(self.watch("sh", "-c", "exit 7"), (7, ""))


if __name__ == "__main__":
    unittest.main()
