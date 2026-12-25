"""Check that the parts of a split test suite add up to the whole suite.

Usage: check_parts.py <test that runs elsewhere> <whole.json> <part.json>...
Each file is the output of `cargo nextest list --message-format json`, the first without a
partition and the others with one each. A test that is in no part, in two parts, or in a
part but not in the whole suite fails the check.
"""

import json
import sys
from collections import Counter
from pathlib import Path


def selected(path: str) -> set[str]:
    """The tests this list would run."""
    suites = json.loads(Path(path).read_text())["rust-suites"]
    return {
        f"{binary} {test}"
        for binary, suite in suites.items()
        for test, about in suite["testcases"].items()
        if about["filter-match"]["status"] == "matches"
    }


def main(arguments: list[str]) -> int:
    elsewhere, *paths = arguments
    try:
        whole, *parts = [selected(path) for path in paths]
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        print(f"parts: cannot read a test list: {error!r}", file=sys.stderr)
        return 1
    if not whole or not parts or not all(parts):
        print("parts: a test list is empty or missing", file=sys.stderr)
        return 1
    times = Counter(test for part in parts for test in part)
    if elsewhere not in whole or elsewhere in times:
        print(f"parts: must be in the whole suite and in no part: {elsewhere}", file=sys.stderr)
        return 1
    wrong = sorted(
        [f"in no part: {test}" for test in whole - times.keys() - {elsewhere}]
        + [f"in {count} parts: {test}" for test, count in times.items() if count > 1]
        + [f"not in the whole suite: {test}" for test in times.keys() - whole]
    )
    if wrong:
        print("\n".join(["parts: the parts do not add up", *wrong[:50]]), file=sys.stderr)
        return 1
    print(
        f"{len(whole)} tests: one runs elsewhere, "
        f"each other one is in exactly one part: {[len(part) for part in parts]}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
