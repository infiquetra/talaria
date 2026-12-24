"""Merge the LCOV reports of a suite that ran in parts, and hold the total to the floor.

A line counts as covered when any part ran it. Every part instruments the same commit, so a
part that is missing, empty or measured different lines fails the check.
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


def merge(parts: list[dict[str, dict[int, int]]]) -> dict[str, dict[int, int]]:
    shape = {name: lines.keys() for name, lines in parts[0].items()}
    for other in parts[1:]:
        if {name: lines.keys() for name, lines in other.items()} != shape:
            raise ValueError("the parts measured different lines")
    return {
        name: {number: sum(part[name][number] for part in parts) for number in numbers}
        for name, numbers in shape.items()
    }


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
