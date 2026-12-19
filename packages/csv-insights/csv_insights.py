#!/usr/bin/env python3
"""CSV Insights: profile a CSV table and print a readable report."""
import argparse
import csv
import os
import statistics
from collections import Counter


def looks_number(value: str) -> bool:
    try:
        float(value)
        return True
    except (TypeError, ValueError):
        return False


def profile(path: str) -> int:
    with open(path, newline="", encoding="utf-8") as handle:
        reader = csv.DictReader(handle)
        rows = list(reader)
        columns = reader.fieldnames or []
    if not rows:
        print("The file has no data rows.")
        return 1
    print(f"CSV Insights - {os.path.basename(path)}")
    print(f"{len(rows)} rows, {len(columns)} columns")
    print("=" * 52)
    for column in columns:
        values = [(row.get(column) or "").strip() for row in rows]
        filled = [value for value in values if value != ""]
        missing = len(values) - len(filled)
        numeric = [float(value) for value in filled if looks_number(value)]
        is_number = len(filled) > 0 and len(numeric) == len(filled)
        kind = "number" if is_number else "text"
        top = Counter(filled).most_common(3)
        top_text = ", ".join(f"{name} ({count})" for name, count in top)
        print(f"{column}")
        print(f"  type: {kind}   values: {len(filled)}   missing: {missing}")
        if is_number and numeric:
            print(
                "  min: {:.2f}   max: {:.2f}   avg: {:.2f}".format(
                    min(numeric), max(numeric), statistics.mean(numeric)
                )
            )
        else:
            unique = len(set(filled))
            print(f"  unique: {unique}")
        if top_text:
            print(f"  top: {top_text}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Profile a CSV file.")
    parser.add_argument("--file", default="", help="path to the CSV file")
    parser.add_argument("--demo", action="store_true", help="use the bundled sample.csv")
    args = parser.parse_args()
    here = os.path.dirname(os.path.abspath(__file__))
    path = args.file
    if args.demo or not path:
        path = os.path.join(here, "sample.csv")
    if not os.path.isfile(path):
        print(f"File not found: {path}")
        print("Pass an existing file with --file path/to/data.csv or run with --demo.")
        return 1
    return profile(path)


if __name__ == "__main__":
    raise SystemExit(main())
