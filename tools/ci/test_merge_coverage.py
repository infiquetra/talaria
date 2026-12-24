"""The suite runs in parts, so the floor must be judged on all of them together."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path

import merge_coverage


def report(files: dict[str, dict[int, int]]) -> str:
    out = []
    for name, lines in files.items():
        out += [f"SF:{name}", *(f"DA:{n},{c}" for n, c in lines.items())]
        out += [f"LF:{len(lines)}", f"LH:{sum(c > 0 for c in lines.values())}", "end_of_record"]
    return "\n".join(out) + "\n"


class MergeCoverageTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.dir = Path(self.temp.name)

    def run_merge(self, *texts: str, parts: int = 2, floor: float = 80) -> tuple[int, str]:
        paths = []
        for index, text in enumerate(texts):
            path = self.dir / f"part{index}.info"
            path.write_text(text)
            paths.append(str(path))
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = merge_coverage.main(
                ["--parts", str(parts), "--floor", str(floor),
                 "--output", str(self.dir / "lcov.info"), *paths]
            )
        return code, output.getvalue()

    def test_a_line_run_by_any_part_counts_once(self) -> None:
        code, said = self.run_merge(
            report({"a.rs": {1: 1, 2: 0, 3: 0, 4: 0, 5: 0}}),
            report({"a.rs": {1: 2, 2: 1, 3: 4, 4: 1, 5: 0}}),
        )
        self.assertEqual(code, 0, said)
        self.assertIn("80.00%", said)
        merged = (self.dir / "lcov.info").read_text()
        self.assertIn("DA:1,3\n", merged)
        self.assertIn("LF:5\nLH:4\n", merged)

    def test_below_the_floor_fails_and_still_writes_the_report(self) -> None:
        code, said = self.run_merge(
            report({"a.rs": {n: int(n < 8) for n in range(10)}}),
            report({"a.rs": {n: 0 for n in range(10)}}),
            floor=80.01,
        )
        self.assertEqual(code, 1)
        self.assertIn("below", said)
        self.assertTrue((self.dir / "lcov.info").is_file())

    def test_rounding_cannot_lift_a_result_to_the_floor(self) -> None:
        lines = {n: int(n < 79_999) for n in range(100_000)}
        code, _ = self.run_merge(report({"a.rs": lines}), report({"a.rs": lines}))
        self.assertEqual(code, 1)

    def test_a_missing_part_fails(self) -> None:
        code, said = self.run_merge(report({"a.rs": {1: 1}}))
        self.assertEqual(code, 1)
        self.assertIn("expected 2", said)

    def test_an_empty_or_damaged_part_fails(self) -> None:
        good = report({"a.rs": {1: 1}})
        for bad in ("", "SF:a.rs\n", "SF:a.rs\nDA:1\nend_of_record\n", "DA:1,1\nend_of_record\n"):
            with self.subTest(bad=bad):
                self.assertEqual(self.run_merge(good, bad)[0], 1)

    def test_parts_that_measured_different_lines_fail(self) -> None:
        # Every part builds the same commit. Different lines mean that one did not.
        good = report({"a.rs": {1: 1, 2: 1}})
        for other in ({"a.rs": {1: 1}}, {"a.rs": {1: 1, 2: 1}, "b.rs": {1: 1}}, {"b.rs": {1: 1, 2: 1}}):
            with self.subTest(other=other):
                code, said = self.run_merge(good, report(other))
                self.assertEqual(code, 1)
                self.assertIn("different", said)

    def test_a_line_only_one_part_measured_still_counts(self) -> None:
        # A program that some tests build adds a line or two. An uncovered one lowers the total.
        lines = {n: 1 for n in range(1, 2001)}
        code, said = self.run_merge(
            report({"a.rs": lines | {2001: 0}}), report({"a.rs": lines})
        )
        self.assertEqual(code, 0, said)
        self.assertIn("2000 of 2001 lines", said)


if __name__ == "__main__":
    unittest.main()
