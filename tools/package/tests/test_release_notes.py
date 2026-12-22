"""The release-notes command prepares Markdown for the tagged release page."""

from __future__ import annotations

import shlex
import shutil
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from .support import repo_root


class ReleaseNotesTests(unittest.TestCase):
    def setUp(self):
        scratch = TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name) / "checkout"
        packager = self.root / "tools/package/package.py"
        packager.parent.mkdir(parents=True)
        shutil.copyfile(repo_root() / "tools/package/package.py", packager)
        self.notes = self.root / "docs/release-notes/v0.9.8.md"
        self.notes.parent.mkdir(parents=True)

    def _run(self, *, root=None, tag="v0.9.8"):
        return subprocess.run(
            [
                sys.executable,
                "-I",
                "tools/package/package.py",
                "release-notes",
                "--tag",
                tag,
                "--notes",
                str(self.notes.relative_to(self.root)),
            ],
            cwd=root or self.root,
            env={},
            capture_output=True,
            timeout=10,
            check=False,
        )

    def _render(self, *, root=None, tag="v0.9.8"):
        result = self._run(root=root, tag=tag)
        self.assertEqual(result.returncode, 0, result.stderr.decode("utf-8"))
        return result.stdout.decode("utf-8")

    def test_rewrites_relative_links_and_preserves_fragments(self):
        (self.root / "README.md").touch()
        (self.root / "docs/formats").mkdir()
        (self.root / "docs/configuration.md").touch()
        self.notes.write_text(
            "[Readme](../../README.md)\n"
            "[Settings](../formats/../configuration.md#local-settings)\n",
            encoding="utf-8",
        )

        rendered = self._render()

        base = "https://github.com/infiquetra/talaria/blob/v0.9.8"
        self.assertIn(f"[Readme]({base}/README.md)", rendered)
        self.assertIn(f"[Settings]({base}/docs/configuration.md#local-settings)", rendered)
        self.assertNotIn("](../", rendered)

    def test_rewrites_every_link_form(self):
        (self.root / "docs/configuration.md").touch()
        settings = "https://github.com/infiquetra/talaria/blob/v0.9.8/docs/configuration.md"
        for written, expected in (
            ('[Titled](../configuration.md "Settings")', f'[Titled]({settings} "Settings")'),
            ("[Bracketed](<../configuration.md>)", f"[Bracketed]({settings})"),
            ("[Wrapped](\n../configuration.md)", f"[Wrapped](\n{settings})"),
            ("[Root](/docs/configuration.md)", f"[Root]({settings})"),
            ("[`Code label`](../configuration.md)", f"[`Code label`]({settings})"),
            ("[reference]: ../configuration.md#local", f"[reference]: {settings}#local"),
            # A stray backtick does not pair with one in a later paragraph.
            ("A ` mark\n\n[After](../configuration.md) `", f"A ` mark\n\n[After]({settings}) `"),
        ):
            with self.subTest(written=written):
                self.notes.write_text(f"{written}\n", encoding="utf-8")
                self.assertTrue(self._render().startswith(f"{expected}\n"))

    def test_rewrites_the_checked_in_release_notes(self):
        rendered = self._render(root=repo_root())
        base = "https://github.com/infiquetra/talaria/blob/v0.9.8/docs"
        for label, destination in (
            ("Updating Talaria", "install.md#updating-talaria"),
            (
                "Checking and recovering local settings",
                "configuration.md#checking-and-recovering-local-settings",
            ),
            ("Update format", "formats/update-v1.md"),
            ("migration guide", "migrating-from-0.6.5.md"),
        ):
            with self.subTest(label=label):
                self.assertIn(f"[{label}]({base}/{destination})", rendered)
        self.assertNotIn("](../", rendered)

    def test_preserves_external_links_anchors_and_code(self):
        (self.root / "docs/configuration.md").touch()
        unchanged = (
            "[External](https://example.com/guide#setup) and [Local](#verify-this-download)\n"
            "\n"
            "```bash\n"
            "printf '%s\\n' '[Ignored](../configuration.md)'\n"
            "```\n"
            "\n"
            "~~~text\n"
            "  [Also ignored](../configuration.md)\n"
            "~~~\n"
            "\n"
            "`[Inline](../configuration.md)` and `` `[With backticks](../configuration.md)` ``"
        )
        self.notes.write_text(
            f"{unchanged} and [Settings](../configuration.md)\n", encoding="utf-8"
        )

        rendered = self._render()

        self.assertTrue(rendered.startswith(unchanged), rendered)
        self.assertIn(
            " and [Settings](https://github.com/infiquetra/talaria/blob/v0.9.8/"
            "docs/configuration.md)",
            rendered,
        )

    def test_appends_tag_specific_verification_commands(self):
        body = "# Talaria v1.2.3\n\nCurated release notes.\n"
        self.notes = self.notes.with_name("v1.2.3.md")
        self.notes.write_text(body, encoding="utf-8")

        rendered = self._render(tag="v1.2.3")

        original, heading, footer = rendered.partition("\n## Verify this download\n")
        self.assertEqual(original.rstrip("\n"), body.rstrip("\n"))
        self.assertTrue(heading, rendered)
        commands = []
        for line in footer.replace("\\\n", " ").splitlines():
            if line.lstrip().startswith(("gh ", "shasum ", "sha256sum ")):
                shell = shlex.shlex(line, posix=True, punctuation_chars=True)
                shell.whitespace_split = True
                commands.append(list(shell))
        archive = "talaria-1.2.3-<target>.tar.gz"
        for command in (
            ["gh", "release", "download", "v1.2.3", "--repo", "infiquetra/talaria",
             "--pattern", archive, "--pattern", "SHA256SUMS"],
            ["shasum", "-a", "256", "-c", "SHA256SUMS", "--ignore-missing"],
            ["sha256sum", "-c", "SHA256SUMS", "--ignore-missing"],
            ["gh", "attestation", "verify", archive, "--repo", "infiquetra/talaria"],
        ):
            with self.subTest(command=command):
                self.assertIn(command, commands)

    def test_reports_missing_notes(self):
        result = self._run()

        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        error = result.stderr.decode("utf-8")
        self.assertIn(self.notes.name, error)
        self.assertRegex(error, r"(?i)missing|not found|no such file|could not read")

    def test_rejects_an_invalid_tag_with_exit_two(self):
        self.notes.write_text("# Curated notes\n", encoding="utf-8")

        result = self._run(tag="v0.9")

        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(result.stdout, b"")
        self.assertRegex(result.stderr.decode("utf-8"), r"(?i)invalid (release )?tag")

    def test_rejects_links_that_escape_the_repository(self):
        (self.root.parent / "outside.md").touch()
        self.notes.write_text("[Outside](../../../outside.md)\n", encoding="utf-8")

        result = self._run()

        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertRegex(result.stderr.decode("utf-8"), r"(?i)escap|outside|travers")
