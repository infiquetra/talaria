"""Merge the LCOV reports of a suite that ran in parts, and hold the total to the floor.

A line counts as covered when any part ran it. Every part instruments the same commit, so a
part that is missing, empty, or measured other files or clearly fewer lines fails the check.
"""

import argparse
import sys
from pathlib import Path


def read(path: Path) -> dict[str, dict[int, int]]:
    files: dict[str, dict[int, int]] = {}
    lines: dict[int, int] | None = None
    for row in path.read_text().splitlines():
        kind, _, value = row.partition(":")
        if kind == "SF":
            if lines is not None:
                raise ValueError(f"{path.name}: a record does not end")
            lines = files.setdefault(value, {})
        elif row == "end_of_record":
            if lines is None:
                raise ValueError(f"{path.name}: a record has no file")
            lines = None
        elif kind == "DA":
            if lines is None:
                raise ValueError(f"{path.name}: a line has no file")
            number, count = value.split(",")[:2]
            lines[int(number)] = lines.get(int(number), 0) + int(count)
    if lines is not None or not any(files.values()):
        raise ValueError(f"{path.name}: the report is empty or cut short")
    return files


# Some tests build programs of their own, and those can add a line that other parts do not
# have: one of 274,635 in the first run. A part that lacks more than this was built wrong.
MISSING_LINES_ALLOWED = 0.001


def merge(parts: list[dict[str, dict[int, int]]]) -> dict[str, dict[int, int]]:
    if any(part.keys() != parts[0].keys() for part in parts):
        raise ValueError("the parts measured different files")
    merged: dict[str, dict[int, int]] = {}
    for part in parts:
        for name, lines in part.items():
            total = merged.setdefault(name, {})
            for number, count in lines.items():
                total[number] = total.get(number, 0) + count
    every = sum(map(len, merged.values()))
    for part in parts:
        if every - sum(map(len, part.values())) > every * MISSING_LINES_ALLOWED:
            raise ValueError("the parts measured different lines")
    return merged


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--parts", type=int, required=True)
    parser.add_argument("--floor", type=float, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("reports", type=Path, nargs="*")
    args = parser.parse_args(arguments)
    try:
        if len(args.reports) != args.parts:
            raise ValueError(f"expected {args.parts} reports, found {len(args.reports)}")
        files = merge([read(path) for path in args.reports])
    except (OSError, ValueError) as error:
        print(f"coverage: {error}", file=sys.stderr)
        return 1
    found = hit = 0
    with args.output.open("w") as out:
        for name in sorted(files):
            lines = files[name]
            covered = sum(count > 0 for count in lines.values())
            found, hit = found + len(lines), hit + covered
            out.write(f"SF:{name}\n")
            out.writelines(f"DA:{number},{lines[number]}\n" for number in sorted(lines))
            out.write(f"LF:{len(lines)}\nLH:{covered}\nend_of_record\n")
    percent = 100 * hit / found
    print(f"line coverage {percent:.2f}% ({hit} of {found} lines), floor {args.floor}%")
    if hit * 100 < args.floor * found:
        print("coverage: below the floor", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
