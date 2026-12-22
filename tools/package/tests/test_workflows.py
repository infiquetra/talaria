"""Structure and shell behavior of the release and package workflows."""

from __future__ import annotations

import re
import shutil
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from time import gmtime, strftime, time

from .support import repo_root, write_script

_FORBIDDEN = "un" + "attended"


def _run_lines(text):
    lines = text.splitlines()
    chosen = []
    index = 0
    while index < len(lines):
        line = lines[index]
        if re.search(r"run:\s*[|>]", line):
            indent = len(line) - len(line.lstrip(" "))
            index += 1
            while index < len(lines):
                current = lines[index]
                if current.strip() == "":
                    chosen.append(current)
                    index += 1
                    continue
                width = len(current) - len(current.lstrip(" "))
                if width <= indent:
                    break
                chosen.append(current)
                index += 1
            continue
        if re.search(r"run:\s*\S", line):
            chosen.append(line)
        index += 1
    return chosen


def _strip_yaml_comment(text):
    in_single = False
    in_double = False
    for index, char in enumerate(text):
        if char == "'" and not in_double:
            in_single = not in_single
        elif char == '"' and not in_single:
            in_double = not in_double
        elif char == "#" and not in_single and not in_double:
            return text[:index]
    return text


def _split_yaml_key(text):
    in_single = False
    in_double = False
    for index, char in enumerate(text):
        if char == "'" and not in_double:
            in_single = not in_single
        elif char == '"' and not in_single:
            in_double = not in_double
        elif char == ":" and not in_single and not in_double:
            rest = text[index + 1 :]
            if rest == "" or rest.startswith(" ") or rest.startswith("\t"):
                return text[:index].strip(), rest.strip()
    raise ValueError(f"expected a YAML key: {text!r}")


_ANCHOR_OR_ALIAS = re.compile(r"(^|\s)[&*](?![&*])[A-Za-z0-9_-]+")
_DOUBLE_ESCAPES = {
    "0": "\0",
    "a": "\a",
    "b": "\b",
    "t": "\t",
    "n": "\n",
    "v": "\v",
    "f": "\f",
    "r": "\r",
    "e": "\x1b",
    " ": " ",
    '"': '"',
    "/": "/",
    "\\": "\\",
    "N": "\u0085",
    "_": "\u00a0",
    "L": "\u2028",
    "P": "\u2029",
}


def _unquoted_pieces(token):
    pieces = []
    buffer = []
    index = 0
    in_single = False
    in_double = False
    while index < len(token):
        char = token[index]
        if in_double:
            if char == "\\":
                index += 2
                continue
            if char == '"':
                in_double = False
            index += 1
            continue
        if in_single:
            if char == "'" and index + 1 < len(token) and token[index + 1] == "'":
                index += 2
                continue
            if char == "'":
                in_single = False
            index += 1
            continue
        if char == '"':
            if buffer:
                pieces.append("".join(buffer))
                buffer = []
            in_double = True
            index += 1
            continue
        if char == "'":
            if buffer:
                pieces.append("".join(buffer))
                buffer = []
            in_single = True
            index += 1
            continue
        buffer.append(char)
        index += 1
    if in_single or in_double:
        raise ValueError(f"unclosed quoted YAML scalar: {token!r}")
    if buffer:
        pieces.append("".join(buffer))
    return pieces


def _reject_anchor_alias_or_merge(token, *, key):
    outside = " ".join(_unquoted_pieces(token))
    if _ANCHOR_OR_ALIAS.search(outside):
        raise ValueError(f"unsupported YAML anchor or alias: {token!r}")
    if key and outside.strip().startswith("<<"):
        raise ValueError(f"unsupported YAML merge key: {token!r}")


def _unescape_double_quoted(body):
    chosen = []
    index = 0
    while index < len(body):
        char = body[index]
        if char != "\\":
            chosen.append(char)
            index += 1
            continue
        if index + 1 >= len(body):
            raise ValueError("dangling escape in double-quoted YAML")
        marker = body[index + 1]
        if marker in _DOUBLE_ESCAPES:
            chosen.append(_DOUBLE_ESCAPES[marker])
            index += 2
            continue
        width = {"x": 2, "u": 4, "U": 8}.get(marker)
        if width is None:
            raise ValueError(f"unsupported YAML escape: \\{marker}")
        digits = body[index + 2 : index + 2 + width]
        if len(digits) != width or any(item not in "0123456789abcdefABCDEF" for item in digits):
            raise ValueError(f"unsupported YAML escape: \\{marker}{digits}")
        chosen.append(chr(int(digits, 16)))
        index += 2 + width
    return "".join(chosen)


def _parse_quoted_scalar(token):
    quote = token[:1]
    if quote not in {"'", '"'}:
        raise ValueError(f"expected a quoted YAML scalar: {token!r}")
    index = 1
    body = []
    while index < len(token):
        char = token[index]
        if quote == "'" and char == "'":
            if index + 1 < len(token) and token[index + 1] == "'":
                body.append("'")
                index += 2
                continue
            return "".join(body), index + 1
        if quote == '"' and char == "\\":
            if index + 1 >= len(token):
                raise ValueError(f"dangling escape in double-quoted YAML: {token!r}")
            body.append(char)
            body.append(token[index + 1])
            index += 2
            continue
        if quote == '"' and char == '"':
            return _unescape_double_quoted("".join(body)), index + 1
        body.append(char)
        index += 1
    raise ValueError(f"unclosed quoted YAML scalar: {token!r}")


def _parse_yaml_scalar(token):
    stripped = token.strip()
    if stripped[:1] in {"'", '"'}:
        value, end = _parse_quoted_scalar(stripped)
        if stripped[end:].strip():
            raise ValueError(f"unsupported YAML scalar syntax: {token!r}")
        return value
    if stripped[:1] in {"&", "*", "!", "{", "["} or stripped.startswith("<<"):
        raise ValueError(f"unsupported YAML syntax: {token!r}")
    return stripped


def _decode_mapping_key(token):
    _reject_anchor_alias_or_merge(token, key=True)
    stripped = token.strip()
    if stripped[:1] in {"'", '"'}:
        value, end = _parse_quoted_scalar(stripped)
        if stripped[end:].strip():
            raise ValueError(f"unsupported YAML key syntax: {token!r}")
        if value == "<<":
            raise ValueError(f"unsupported YAML merge key: {token!r}")
        if value == "":
            raise ValueError(f"empty YAML key: {token!r}")
        return value
    if stripped.startswith("<<"):
        raise ValueError(f"unsupported YAML merge key: {token!r}")
    if stripped[:1] in {"&", "*", "!", "{", "["}:
        raise ValueError(f"unsupported YAML key syntax: {token!r}")
    if stripped == "":
        raise ValueError(f"empty YAML key: {token!r}")
    return stripped


def _flow_items(text, start, end):
    items = []
    buffer = []
    depth = 0
    in_single = False
    in_double = False
    index = start
    while index < end:
        char = text[index]
        if char == "'" and not in_double:
            in_single = not in_single
            buffer.append(char)
        elif char == '"' and not in_single:
            in_double = not in_double
            buffer.append(char)
        elif not in_single and not in_double and char in "[{":
            depth += 1
            buffer.append(char)
        elif not in_single and not in_double and char in "]}":
            depth -= 1
            buffer.append(char)
        elif char == "," and depth == 0 and not in_single and not in_double:
            items.append("".join(buffer).strip())
            buffer = []
        else:
            buffer.append(char)
        index += 1
    tail = "".join(buffer).strip()
    if tail:
        items.append(tail)
    return items


def _parse_flow_sequence(token):
    if not token.startswith("["):
        raise ValueError(f"expected a flow sequence: {token!r}")
    closing = token.rfind("]")
    if closing < 1 or token[closing + 1 :].strip():
        raise ValueError(f"unclosed flow sequence: {token!r}")
    items = []
    for item in _flow_items(token, 1, closing):
        if not item:
            items.append(None)
            continue
        _reject_anchor_alias_or_merge(item, key=False)
        if item[:1] == "{":
            raise ValueError(f"unsupported YAML flow mapping: {item!r}")
        items.append(_parse_yaml_scalar(item))
    return items


def _is_block_scalar(token):
    if token[:1] not in {"|", ">"}:
        return False
    return token[1:] in {"", "-", "+"} or token[1:].isdigit()


def _grants_write(permissions):
    if permissions is None:
        return False
    if isinstance(permissions, str):
        return permissions in {"write", "write-all"}
    if isinstance(permissions, dict):
        return any(value == "write" for value in permissions.values())
    return True


class _WorkflowYaml:
    """Indentation parser for the workflow mapping these tests inspect."""

    def __init__(self, text):
        self.lines = text.splitlines()

    def parse(self):
        self.index = 0
        document = self._mapping(0)
        if self._peek()[1] is not None:
            line_number, _, line = self._peek()
            raise ValueError(f"trailing YAML at line {line_number + 1}: {line!r}")
        return document

    def _peek(self):
        index = self.index
        while index < len(self.lines):
            line = self.lines[index]
            if line.strip() == "" or line.lstrip().startswith("#"):
                index += 1
                continue
            indent = len(line) - len(line.lstrip(" "))
            if "\t" in line[:indent]:
                raise ValueError(f"tab indentation at line {index + 1}")
            return index, indent, line
        return None, None, None

    def _mapping(self, key_indent):
        mapping = {}
        while True:
            position, indent, line = self._peek()
            if position is None or indent != key_indent:
                break
            content = _strip_yaml_comment(line[indent:]).rstrip()
            if content.startswith("-"):
                break
            self.index = position + 1
            key, value = _split_yaml_key(content)
            mapping[_decode_mapping_key(key)] = self._value(key_indent, value)
        return mapping

    def _value(self, key_indent, token):
        if _is_block_scalar(token):
            return self._block(key_indent)
        if token == "":
            _, indent, line = self._peek()
            if indent is None or indent <= key_indent:
                return None
            if line.lstrip().startswith("-"):
                return self._sequence(indent)
            return self._mapping(indent)
        _reject_anchor_alias_or_merge(token, key=False)
        if token[:1] == "{":
            raise ValueError(f"unsupported YAML flow mapping: {token!r}")
        if token[:1] == "[":
            return _parse_flow_sequence(token)
        return _parse_yaml_scalar(token)

    def _sequence(self, dash_indent):
        items = []
        while True:
            position, indent, line = self._peek()
            if position is None or indent != dash_indent:
                break
            content = line[indent:]
            if not content.startswith("-"):
                break
            self.index = position + 1
            rest = content[1:].lstrip(" ") if content.startswith("- ") or content == "-" else None
            if rest is None:
                raise ValueError(f"malformed sequence item at line {position + 1}")
            rest = _strip_yaml_comment(rest).strip()
            if rest == "":
                _, nested_indent, nested_line = self._peek()
                if nested_indent is None or nested_indent <= dash_indent:
                    items.append(None)
                elif nested_line.lstrip().startswith("-"):
                    items.append(self._sequence(nested_indent))
                else:
                    items.append(self._mapping(nested_indent))
            elif rest[:1] == "{":
                raise ValueError(f"unsupported YAML flow mapping: {rest!r}")
            elif rest[:1] == "[":
                items.append(_parse_flow_sequence(rest))
            elif ":" in rest:
                key, value = _split_yaml_key(rest)
                items.append(self._mapping_from(dash_indent + 2, key, value))
            else:
                items.append(_parse_yaml_scalar(rest))
        return items

    def _mapping_from(self, key_indent, key, token):
        mapping = {_decode_mapping_key(key): self._value(key_indent, token)}
        mapping.update(self._mapping(key_indent))
        return mapping

    def _block(self, parent_indent):
        chosen = []
        content_indent = None
        while self.index < len(self.lines):
            line = self.lines[self.index]
            if line.strip() == "":
                if content_indent is None:
                    self.index += 1
                    continue
                chosen.append("")
                self.index += 1
                continue
            indent = len(line) - len(line.lstrip(" "))
            if content_indent is None:
                if indent <= parent_indent:
                    break
                content_indent = indent
            if indent < content_indent:
                break
            chosen.append(line[content_indent:])
            self.index += 1
        return "\n".join(chosen)


def _load_workflow_yaml(text):
    return _WorkflowYaml(text).parse()


def _shell_step(step, directory, env):
    """Run a workflow shell fragment with synthetic inputs and no inherited credentials."""
    return subprocess.run(
        ["/bin/bash", "-eo", "pipefail", "-c", step["run"]],
        cwd=directory,
        env={
            "HOME": str(directory),
            "PATH": str(directory),
            "GITHUB_OUTPUT": str(directory / "output"),
            **env,
        },
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=10,
        check=False,
    )


class WorkflowTests(unittest.TestCase):
    def test_release_and_package_workflows_shape(self):
        root = repo_root() / ".github" / "workflows"
        release = (root / "release.yml").read_text(encoding="utf-8")
        build_path = root / "package-build.yml"
        check_path = root / "package-check.yml"
        self.assertTrue(build_path.is_file(), "jobs missing")
        self.assertTrue(check_path.is_file(), "jobs missing")
        build = build_path.read_text(encoding="utf-8")
        check = check_path.read_text(encoding="utf-8")
        for key in ("check:", "build:", "publish:", "tap:"):
            self.assertIn(f"\n  {key}\n", f"\n{release}", "jobs missing")

        self.assertIn("id: resolve", release, "jobs missing")
        self.assertIn(
            "=~ ^v[0-9]+\\.[0-9]+\\.[0-9]+(-[0-9A-Za-z.]+)?$",
            release,
            "jobs missing",
        )
        for step in (
            "Check out the tagged tree",
            "Install the pinned toolchain",
            "The tag agrees with the workspace version",
            "Project check",
        ):
            self.assertIn(step, release, "jobs missing")

        self.assertIn("--verify-tag", release, "jobs missing")
        for text in (release, build, check):
            self.assertNotIn("--clobber", text, "jobs missing")
            self.assertNotIn("cargo publish", text, "jobs missing")
            self.assertNotIn(_FORBIDDEN, text, "jobs missing")

        tap_at = release.index("\n  tap:\n")
        token = "secrets.HOMEBREW_TAP_TOKEN"
        self.assertEqual(release.find(token), release.rfind(token), "jobs missing")
        self.assertGreater(release.find(token), tap_at, "jobs missing")
        self.assertIn("if: needs.check.outputs.prerelease == 'false'", release, "jobs missing")
        self.assertIn('-z "$HOMEBREW_TAP_TOKEN"', release[tap_at:], "jobs missing")
        self.assertLess(
            release.find("gh pr list", tap_at),
            release.find("git commit", tap_at),
            "jobs missing",
        )

        for text in (release, build, check):
            for line in _run_lines(text):
                self.assertNotIn("${{ inputs.version }}", line, "jobs missing")
            for line in text.splitlines():
                stripped = line.strip()
                if not stripped.startswith("uses:") and " uses:" not in f" {stripped}":
                    if "uses:" not in stripped:
                        continue
                if "uses:" not in stripped:
                    continue
                if "./" in stripped:
                    continue
                self.assertRegex(stripped, r"@[0-9a-f]{40} #", "jobs missing")

        self.assertIn("package.py targets --json", build, "jobs missing")
        self.assertIn("fromJSON(needs.plan.outputs.matrix)", build, "jobs missing")
        check_at = release.index("\n  check:\n")
        build_at = release.index("\n  build:\n")
        self.assertIn("package.py version-gate", release[check_at:build_at], "jobs missing")
        self.assertIn("rustup toolchain install", check, "jobs missing")
        self.assertIn('PACKAGE_REQUIRE_RUBY: "1"', check, "jobs missing")

        # Package discovery registers this test by name. Keep each additional
        # contract in its own subtest so one failure does not hide the others.
        for check_contract in (
            self._missing_tap_token_fails_after_publication,
            self._tap_secret_is_confined,
            self._smoke_schedule_and_permissions,
            self._smoke_install_and_version,
            self._smoke_version_outcomes,
        ):
            with self.subTest(contract=check_contract.__name__):
                check_contract()

    def _run_publish(
        self, directory, tag, *, has_notes=True, older_packager=False,
        existing_release=False, create_status=0,
    ):
        workflow = repo_root() / ".github/workflows/release.yml"
        publish = _load_workflow_yaml(workflow.read_text(encoding="utf-8"))["jobs"]["publish"]
        (step,) = [s for s in publish["steps"] if s.get("name") == "Create or complete the release"]
        for scope in (publish, step):
            self.assertNotIn(scope.get("continue-on-error"), ("true", True))

        notes = directory / "docs/release-notes" / f"{tag.partition('-')[0]}.md"
        if has_notes:
            notes.parent.mkdir(parents=True, exist_ok=True)
            notes.write_text("# Curated release notes\n", encoding="utf-8")
        packager = directory / "tools/package/package.py"
        packager.parent.mkdir(parents=True)
        shutil.copyfile(repo_root() / "tools/package/package.py", packager)
        dist = directory / "dist"
        dist.mkdir()
        archive = f"talaria-{tag[1:]}-x86_64-unknown-linux-musl.tar.gz"
        (dist / archive).write_text("release archive fixture\n", encoding="utf-8")
        (dist / "SHA256SUMS").write_text("checksum manifest fixture\n", encoding="utf-8")
        runner_temp = directory / "runner"
        runner_temp.mkdir()

        for command in ("cat", "mkdir", "mktemp", "rm"):
            executable = shutil.which(command, path="/usr/bin:/bin")
            self.assertIsNotNone(executable, command)
            (directory / command).symlink_to(executable)

        write_script(
            directory / "gh",
            """set -eu
printf '%s\\t' "$@" >> gh-calls
printf '\\n' >> gh-calls
case "$1 $2" in
  'release view')
    [ "$EXISTING_RELEASE" = true ] || exit 1
    if [ "${4:-}" = --json ]; then printf '1\\n'; fi
    ;;
  'release download') /bin/cp dist/SHA256SUMS "$5/SHA256SUMS" ;;
  'release upload') test -f "$4" ;;
  'release create')
    while [ "$#" -gt 0 ]; do
      if [ "$1" = --notes-file ]; then cat "$2" > published-notes; fi
      shift
    done
    if [ "$CREATE_STATUS" -ne 0 ]; then
      echo 'fixture: release creation failed' >&2
      exit "$CREATE_STATUS"
    fi
    ;;
  *) echo 'fixture: unexpected GitHub command' >&2; exit 90 ;;
esac
""",
        )
        write_script(
            directory / "python3",
            """set -eu
if [ "$1" = -I ]; then shift; fi
case "$1" in
  tools/package/package.py|*/tools/package/package.py) shift ;;
  *) echo 'fixture: expected the package tool' >&2; exit 91 ;;
esac
printf '%s\\t' "$@" >> package-calls
printf '\\n' >> package-calls
case "$1" in
  release-notes)
    if [ "$OLDER_PACKAGER" = true ]; then
      echo 'package.py: invalid choice: release-notes' >&2
      exit 2
    fi
    while [ "$1" != --notes ]; do shift; done
    cat "$2"
    printf '\\n## Verify this download\\n\\nRendered by package.py.\\n'
    ;;
  plan-upload)
    test -f "$2" && test -f "$3/SHA256SUMS" || exit 92
    printf '%s\\n' "$ARCHIVE"
    ;;
  *) echo 'fixture: unexpected package command' >&2; exit 93 ;;
esac
""",
        )
        result = _shell_step(
            step, directory,
            {
                "TAG": tag,
                "PRERELEASE": str("-" in tag).lower(),
                "EXISTING_RELEASE": str(existing_release).lower(),
                "OLDER_PACKAGER": str(older_packager).lower(),
                "CREATE_STATUS": str(create_status),
                "RUNNER_TEMP": str(runner_temp),
                "ARCHIVE": archive,
            },
        )
        return (
            result,
            self._publish_calls(directory / "gh-calls"),
            self._publish_calls(directory / "package-calls"),
        )

    def _publish_calls(self, path):
        if not path.is_file():
            return []
        return [
            line.rstrip("\t").split("\t")
            for line in path.read_text(encoding="utf-8").splitlines()
        ]

    def _created_release(self, calls, tag, result):
        creates = [call for call in calls if call[:2] == ["release", "create"]]
        self.assertEqual(len(creates), 1, result.stdout)
        (create,) = creates
        self.assertEqual(create[2], tag)
        self.assertIn("--verify-tag", create)
        self.assertIn(f"dist/talaria-{tag[1:]}-x86_64-unknown-linux-musl.tar.gz", create)
        self.assertIn("dist/SHA256SUMS", create)
        return create

    def test_publishes_curated_notes_for_a_final_tag(self):
        with TemporaryDirectory() as tmp:
            directory = Path(tmp)
            result, calls, package_calls = self._run_publish(directory, "v0.9.8")

            self.assertEqual(result.returncode, 0, result.stdout)
            create = self._created_release(calls, "v0.9.8", result)
            self.assertIn("--notes-file", create)
            self.assertNotIn("--generate-notes", create)
            self.assertNotIn("--prerelease", create)
            (render,) = [call for call in package_calls if call[0] == "release-notes"]
            self.assertEqual(render[render.index("--tag") + 1], "v0.9.8")
            notes = directory / render[render.index("--notes") + 1]
            self.assertEqual(notes.resolve(), directory.resolve() / "docs/release-notes/v0.9.8.md")
            self.assertEqual(
                (directory / "published-notes").read_bytes(),
                notes.read_bytes() + b"\n## Verify this download\n\nRendered by package.py.\n",
            )

    def test_prerelease_uses_generated_notes_even_if_final_notes_exist(self):
        with TemporaryDirectory() as tmp:
            directory = Path(tmp)
            notes = directory / "docs/release-notes/v0.9.9-rc.2.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("# Curated release candidate notes\n", encoding="utf-8")
            result, calls, package_calls = self._run_publish(directory, "v0.9.9-rc.2")

        self.assertEqual(result.returncode, 0, result.stdout)
        create = self._created_release(calls, "v0.9.9-rc.2", result)
        self.assertIn("--generate-notes", create)
        self.assertIn("--prerelease", create)
        self.assertNotIn("--notes-file", create)
        self.assertEqual(package_calls, [])

    def test_warns_and_generates_notes_when_final_notes_are_missing(self):
        with TemporaryDirectory() as tmp:
            result, calls, _ = self._run_publish(Path(tmp), "v0.9.8", has_notes=False)

        self.assertEqual(result.returncode, 0, result.stdout)
        create = self._created_release(calls, "v0.9.8", result)
        self.assertIn("--generate-notes", create)
        self.assertNotIn("--notes-file", create)
        self.assertNotIn("--prerelease", create)
        self.assertIn("::warning::", result.stdout)

    def test_warns_and_generates_notes_when_the_tag_has_an_older_packager(self):
        with TemporaryDirectory() as tmp:
            result, calls, package_calls = self._run_publish(Path(tmp), "v0.9.8", older_packager=True)

        self.assertEqual(result.returncode, 0, result.stdout)
        create = self._created_release(calls, "v0.9.8", result)
        self.assertIn("--generate-notes", create)
        self.assertNotIn("--notes-file", create)
        self.assertNotIn("--prerelease", create)
        self.assertIn("::warning::", result.stdout)
        self.assertIn("release-notes", [call[0] for call in package_calls])

    def test_rerun_only_uploads_missing_assets_to_the_existing_release(self):
        with TemporaryDirectory() as tmp:
            result, calls, package_calls = self._run_publish(Path(tmp), "v0.9.8", existing_release=True)

        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertEqual(package_calls, [["plan-upload", "dist/SHA256SUMS", "existing"]])
        self.assertEqual([call[:2] for call in calls], [
            ["release", "view"], ["release", "view"], ["release", "download"], ["release", "upload"],
        ])
        self.assertEqual(calls[-1][2:], ["v0.9.8", "dist/talaria-0.9.8-x86_64-unknown-linux-musl.tar.gz"])

    def test_failed_release_creation_stays_visible(self):
        with TemporaryDirectory() as tmp:
            result, calls, _ = self._run_publish(Path(tmp), "v0.9.8", create_status=37)

        self._created_release(calls, "v0.9.8", result)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("fixture: release creation failed", result.stdout)

    def _missing_tap_token_fails_after_publication(self):
        path = repo_root() / ".github/workflows/release.yml"
        tap = _load_workflow_yaml(path.read_text(encoding="utf-8"))["jobs"]["tap"]
        self.assertIn("publish", tap["needs"])
        self.assertEqual(tap["if"], "needs.check.outputs.prerelease == 'false'")
        self.assertNotIn(tap.get("continue-on-error"), ("true", True))
        (guard,) = [s for s in tap["steps"] if '-z "$HOMEBREW_TAP_TOKEN"' in s.get("run", "")]
        self.assertNotIn(guard.get("continue-on-error"), ("true", True))
        with TemporaryDirectory() as tmp:
            result = _shell_step(guard, Path(tmp), {"HOMEBREW_TAP_TOKEN": ""})
            present = _shell_step(guard, Path(tmp), {"HOMEBREW_TAP_TOKEN": "fixture"})
        self.assertEqual(present.returncode, 0, present.stdout)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        message = result.stdout.lower()
        self.assertIn("homebrew_tap_token", message)
        self.assertRegex(message, r"github release.*archives?.*(succeed|publish|upload)")
        self.assertRegex(message, r"(homebrew|tap).*\b(pr|pull request)\b")
        self.assertRegex(message, r"fail|could not|not (opened|created)")

    def _tap_secret_is_confined(self):
        root = repo_root() / ".github/workflows"
        secret = re.compile(
            r"""\bsecrets\s*(?:\.\s*HOMEBREW_TAP_TOKEN\b|\[\s*['"]HOMEBREW_TAP_TOKEN['"]\s*\])""",
            re.IGNORECASE,
        )
        references = [
            path.name
            for path in sorted(root.glob("*.yml"))
            for _ in secret.finditer(path.read_text(encoding="utf-8"))
        ]
        self.assertEqual(references, ["release.yml"])
        release = _load_workflow_yaml((root / "release.yml").read_text(encoding="utf-8"))
        self.assertRegex(release["jobs"]["tap"]["env"]["HOMEBREW_TAP_TOKEN"], secret)

    def _smoke_workflow(self):
        path = repo_root() / ".github/workflows/homebrew-smoke.yml"
        self.assertTrue(path.is_file(), "missing public Homebrew smoke workflow")
        text = path.read_text(encoding="utf-8")
        return text, _load_workflow_yaml(text)

    def _smoke_schedule_and_permissions(self):
        text, document = self._smoke_workflow()
        triggers = document["on"]
        self.assertEqual(set(triggers), {"workflow_dispatch", "schedule"})
        (daily,) = triggers["schedule"]
        minute, hour, *calendar = daily["cron"].split()
        self.assertIn(int(minute), range(60))
        self.assertIn(int(hour), range(24))
        self.assertEqual(calendar, ["*", "*", "*"])
        self.assertNotRegex(text, r"(?m)^\s*paths(?:-ignore)?:")
        self.assertNotRegex(text, r"(?i)\bsecrets\s*[.\[]")
        self.assertEqual(document["permissions"], {"contents": "read"})
        for job in document["jobs"].values():
            self.assertFalse(_grants_write(job.get("permissions")))
            for step in job["steps"]:
                for expr in re.findall(r"\$\{\{(.*?)\}\}", step.get("run", ""), re.DOTALL):
                    # Only runner / matrix OS names are fixed by this workflow.
                    self.assertIn(expr.strip(), ("runner.os", "matrix.os"))
                if "uses" in step:
                    self.assertRegex(step["uses"], r"^[^@\s]+@[0-9a-f]{40}$")
                    self.assertRegex(text, re.escape(step["uses"]) + r"\s+#\s*\S+")

    def _install_job(self):
        _, document = self._smoke_workflow()
        (job,) = [
            job
            for job in document["jobs"].values()
            if any(
                "brew install infiquetra/talaria/talaria" in step.get("run", "")
                for step in job["steps"]
            )
        ]
        return job

    def _smoke_install_and_version(self):
        job = self._install_job()
        axis = re.fullmatch(r"\s*\$\{\{\s*matrix\.(\w+)\s*\}\}\s*", job["runs-on"])
        self.assertIsNotNone(axis, "the matrix must select the runner")
        matrix = job["strategy"]["matrix"]
        key = axis.group(1)
        runners = matrix.get(key, []) + [
            row[key] for row in matrix.get("include", []) if key in row
        ]
        self.assertIn("ubuntu-latest", runners)
        self.assertTrue(any(runner.startswith("macos-") for runner in runners))
        steps = job["steps"]
        (install,) = [
            s for s in steps if "brew install infiquetra/talaria/talaria" in s.get("run", "")
        ]
        (version,) = [s for s in steps if "talaria --version" in s.get("run", "")]
        self.assertLessEqual(steps.index(install), steps.index(version))
        for scope in (job, install):
            self.assertNotIn(scope.get("continue-on-error"), ("true", True))
        with TemporaryDirectory() as tmp:
            directory = Path(tmp)
            write_script(directory / "brew", 'echo "$*" >> brew-calls\nexit 23\n')
            write_script(
                directory / "talaria",
                "printf 'talaria 1.2.3\\nhermes: tested against v0.23.1 (12345678)\\n'\n",
            )
            result = _shell_step(install, directory, {})
            calls = (directory / "brew-calls").read_text().splitlines()
            reported = _shell_step(version, directory, {})
            self.assertEqual(reported.returncode, 0, reported.stdout)
            self.assertEqual((directory / "output").read_text().splitlines(), ["version=1.2.3"])
        self.assertIn("install infiquetra/talaria/talaria", calls, result.stdout)
        self.assertNotEqual(result.returncode, 0, result.stdout)

    def _smoke_version_outcomes(self):
        job = self._install_job()
        # Exercise the actual comparison step with the same four values its env supplies.
        inputs = {"INSTALLED", "LATEST_FINAL", "PREVIOUS_FINAL", "PUBLISHED_AT"}
        (step,) = [s for s in job["steps"] if inputs <= s.get("env", {}).keys()]
        self.assertNotIn(step.get("continue-on-error"), ("true", True))
        for name in inputs:
            self.assertRegex(step["env"][name], r"\$\{\{.+\}\}", name)
        for installed, age, outcome in [
            ("1.2.3", 100_000, "pass"),
            ("1.2.2", 86_390, "warn"),
            ("1.2.2", 86_400, "fail"),
            ("1.2.2", 100_000, "fail"),
            ("1.2.1", 60, "fail"),
        ]:
            with self.subTest(installed=installed, age=age), TemporaryDirectory() as tmp:
                published = strftime("%Y-%m-%dT%H:%M:%SZ", gmtime(time() - age))
                result = _shell_step(
                    step,
                    Path(tmp),
                    {
                        "PATH": "/usr/bin:/bin",
                        "INSTALLED": installed,
                        "PREVIOUS_FINAL": "1.2.2",
                        "LATEST_FINAL": "1.2.3",
                        "PUBLISHED_AT": published,
                    },
                )
                message = result.stdout.lower()
                if outcome == "fail":
                    self.assertNotEqual(result.returncode, 0, message)
                    self.assertIn(installed, message)
                    self.assertIn("1.2.3", message)
                else:
                    self.assertEqual(result.returncode, 0, message)
                    self.assertEqual("::warning" in message, outcome == "warn", message)
                    if outcome == "warn":
                        for term in ("tap", "pending", "grace"):
                            self.assertIn(term, message)
                        self.assertRegex(message, r"\b(pr|pull request)\b")

    def test_release_workflow_permissions_are_least_privilege(self):
        path = repo_root() / ".github" / "workflows" / "release.yml"
        document = _load_workflow_yaml(path.read_text(encoding="utf-8"))
        permissions = document["permissions"]
        jobs = document["jobs"]

        with self.subTest("workflow"):
            self.assertEqual(permissions, {"contents": "read"})
            self.assertNotIn("write", permissions.values())

        with self.subTest("publish"):
            self.assertEqual(
                jobs["publish"]["permissions"],
                {
                    "contents": "write",
                    "id-token": "write",
                    "attestations": "write",
                },
            )

        with self.subTest("tap"):
            self.assertEqual(jobs["tap"]["permissions"], {"contents": "read"})

        declared = {name for name, job in jobs.items() if "permissions" in job}
        with self.subTest("declared"):
            self.assertEqual(declared, {"publish", "tap"})

        writers = []
        for name, job in jobs.items():
            granted = job["permissions"] if "permissions" in job else permissions
            if _grants_write(granted):
                writers.append(name)
            if name == "publish":
                continue
            with self.subTest(job=name):
                self.assertFalse(_grants_write(granted), f"{name} grants a write scope")

        with self.subTest("writers"):
            self.assertEqual(writers, ["publish"])

    def test_quoted_permission_keys_cannot_hide_a_write_override(self):
        spellings = (
            '"permissions"',
            "'permissions'",
            '"permiss\\u0069ons"',
        )
        for spelling in spellings:
            text = (
                "permissions:\n"
                "  contents: read\n"
                "jobs:\n"
                "  check:\n"
                f"    {spelling}:\n"
                "      contents: write\n"
            )
            with self.subTest(spelling=spelling):
                document = _load_workflow_yaml(text)
                granted = document["jobs"]["check"]["permissions"]
                self.assertEqual(granted, {"contents": "write"})
                self.assertTrue(_grants_write(granted))

    def test_unsupported_workflow_yaml_fails_closed(self):
        samples = {
            "flow mapping": "jobs:\n  check:\n    permissions: {contents: write}\n",
            "merge key": "jobs:\n  check:\n    <<: *base\n",
            "anchor": "jobs:\n  check: &job\n    runs-on: ubuntu-latest\n",
            "alias": "jobs:\n  check:\n    permissions: *alias\n",
        }
        for name, text in samples.items():
            with self.subTest(name=name):
                with self.assertRaises(ValueError):
                    _load_workflow_yaml(text)
