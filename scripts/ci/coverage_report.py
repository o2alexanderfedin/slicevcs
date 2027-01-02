#!/usr/bin/env python3
"""Coverage of the product code, from all test programs together.

The lines and regions to cover come only from the product: the command and the
library, built without `cfg(test)`. So test code does not raise the number, and
product code that never runs counts as not covered. A line is covered if the
product or a Rust test program ran it.
"""
import argparse
import functools
import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path


@functools.cache
def source(name, root):
    """The name below the source folder, or None for other files."""
    path = Path(name).resolve()
    return str(path.relative_to(root)) if path.is_relative_to(root) else None


def export(args, objects, form):
    command = [args.llvm_cov, "export", f"--format={form}", f"--instr-profile={args.profile}", objects[0]]
    for item in objects[1:]:
        command += ["--object", item]
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout


def lines(text, root):
    """{file: {line: count}}"""
    found, name = defaultdict(dict), None
    for row in text.splitlines():
        if row.startswith("SF:"):
            name = source(row[3:], root)
        elif row.startswith("DA:") and name:
            number, count = row[3:].split(",")[:2]
            found[name][int(number)] = max(found[name].get(int(number), 0), int(count))
    return found


def regions(text, root):
    """{file: {(line, column, end line, end column): count}}, code regions only"""
    found = defaultdict(dict)
    for function in json.loads(text)["data"][0]["functions"]:
        for region in function["regions"]:
            name = source(function["filenames"][region[5]], root)
            if region[7] != 0 or name is None:
                continue
            file, key = found[name], tuple(region[:4])
            file[key] = max(file.get(key, 0), region[4])
    return found


def ranges(numbers):
    """[1, 2, 3, 7] -> "1-3 7" """
    parts = []
    for number in sorted(numbers):
        if parts and parts[-1][1] == number - 1:
            parts[-1][1] = number
        else:
            parts.append([number, number])
    return " ".join(str(a) if a == b else f"{a}-{b}" for a, b in parts)


def percent(hit, total):
    return 100 * hit / total if total else 100.0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--llvm-cov", required=True)
    parser.add_argument("--profile", required=True)
    parser.add_argument("--root", required=True, type=lambda p: Path(p).resolve())
    parser.add_argument("--product", nargs="+", required=True)
    parser.add_argument("--tests", nargs="+", required=True)
    parser.add_argument("--min-lines", type=float, required=True)
    args = parser.parse_args()

    product_lines = lines(export(args, args.product, "lcov"), args.root)
    test_lines = lines(export(args, args.tests, "lcov"), args.root)
    product_regions = regions(export(args, args.product, "text"), args.root)
    test_regions = regions(export(args, args.tests, "text"), args.root)
    # A file that is missing from the report would count as covered.
    missing = [name for name in (str(p.relative_to(args.root)) for p in args.root.rglob("*.rs"))
               if name not in product_lines and name not in ("lib.rs", "native_ignore_tests.rs")]
    if missing:
        sys.exit(f"no coverage data for {missing}")

    totals = [0, 0, 0, 0]
    gaps = []
    print(f"{'file':38} {'lines':>12} {'%':>6} {'regions':>12} {'%':>6}")
    for name in sorted(product_lines):
        todo = [n for n, count in product_lines[name].items()
                if not count and not test_lines[name].get(n)]
        line_total = len(product_lines[name])
        line_hit = line_total - len(todo)
        region_total = len(product_regions[name])
        region_hit = sum(1 for key, count in product_regions[name].items()
                         if count or test_regions[name].get(key))
        for i, value in enumerate((line_hit, line_total, region_hit, region_total)):
            totals[i] += value
        print(f"{name:38} {line_hit:>6}/{line_total:<5} {percent(line_hit, line_total):6.2f}"
              f" {region_hit:>6}/{region_total:<5} {percent(region_hit, region_total):6.2f}")
        if todo:
            gaps.append(f"NOT_COVERED {name} {ranges(todo)}")
    print("\n".join(gaps))
    line_percent = percent(totals[0], totals[1])
    print(f"COVERAGE lines={line_percent:.2f}% ({totals[0]}/{totals[1]})"
          f" regions={percent(totals[2], totals[3]):.2f}% ({totals[2]}/{totals[3]})")
    if line_percent < args.min_lines:
        sys.exit(f"line coverage is below {args.min_lines}%")
    print("COVERAGE_PASS")


if __name__ == "__main__":
    main()
