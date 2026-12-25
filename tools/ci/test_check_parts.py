"""The parts of a split suite must add up to the suite, with nothing lost or run twice."""

import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

import check_parts


def listing(chosen: set[str], every: dict[str, bool]) -> str:
    """What `cargo nextest list --message-format json` prints: every test and why it is out."""
    suites: dict[str, dict] = {}
    for name, ignored in every.items():
        binary, test = name.split(" ")
        match = {"status": "matches"} if name in chosen else {
            "status": "mismatch", "reason": "ignored" if ignored else "partition"}
        suites.setdefault(binary, {"testcases": {}})["testcases"][test] = {
            "ignored": ignored, "filter-match": match}
    return json.dumps({"rust-suites": suites})


EVERY = {"a one": False, "a two": False, "a else": False, "b one": False, "b slow": True}
RUN = {"a one", "a two", "a else", "b one"}


class CheckPartsTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.dir = Path(self.temp.name)

    def check(self, whole: str, *parts: str, elsewhere: str = "a else") -> tuple[int, str]:
        paths = []
        for index, text in enumerate((whole, *parts)):
            path = self.dir / f"{index}.json"
            path.write_text(text)
            paths.append(str(path))
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            return check_parts.main([elsewhere, *paths]), output.getvalue()

    def test_parts_that_add_up_pass(self) -> None:
        code, said = self.check(
            listing(RUN, EVERY), listing({"a one", "b one"}, EVERY), listing({"a two"}, EVERY)
        )
        self.assertEqual(code, 0, said)
        self.assertIn("4 tests: one runs elsewhere", said)

    def test_a_test_in_no_part_fails_and_is_named(self) -> None:
        code, said = self.check(
            listing(RUN, EVERY), listing({"a one"}, EVERY), listing({"a two"}, EVERY)
        )
        self.assertEqual(code, 1)
        self.assertIn("b one", said)

    def test_a_test_in_two_parts_fails(self) -> None:
        code, _ = self.check(
            listing(RUN, EVERY), listing({"a one", "a two", "b one"}, EVERY), listing({"a two"}, EVERY)
        )
        self.assertEqual(code, 1)

    def test_the_test_that_runs_elsewhere_must_exist_and_be_in_no_part(self) -> None:
        both = listing({"a one", "b one"}, EVERY), listing({"a two"}, EVERY)
        code, said = self.check(listing(RUN, EVERY), *both, elsewhere="a renamed")
        self.assertEqual(code, 1)
        self.assertIn("a renamed", said)
        code, said = self.check(
            listing(RUN, EVERY), listing({"a one", "b one", "a else"}, EVERY), listing({"a two"}, EVERY)
        )
        self.assertEqual(code, 1)
        self.assertIn("a else", said)

    def test_a_test_the_whole_run_leaves_out_fails(self) -> None:
        code, _ = self.check(
            listing(RUN, EVERY), listing({"a one", "b one"}, EVERY), listing({"a two", "b slow"}, EVERY)
        )
        self.assertEqual(code, 1)

    def test_an_empty_list_or_part_fails(self) -> None:
        self.assertEqual(self.check(listing(set(), EVERY), listing(set(), EVERY))[0], 1)
        self.assertEqual(self.check(listing(RUN, EVERY), listing({"a one", "a two", "b one"}, EVERY), listing(set(), EVERY))[0], 1)
        self.assertEqual(self.check(listing(RUN, EVERY))[0], 1)

    def test_an_unreadable_list_fails(self) -> None:
        for bad in ("", "{}", "[]", '{"rust-suites": {"a": {}}}'):
            with self.subTest(bad=bad):
                self.assertEqual(self.check(listing(RUN, EVERY), bad)[0], 1)


if __name__ == "__main__":
    unittest.main()
