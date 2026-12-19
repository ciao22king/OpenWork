#!/usr/bin/env python3
"""Demo for the TextKit library."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import textkit  # noqa: E402

SAMPLE = (
    "OpenWork helps you build small tools in the language you already know. "
    "TextKit shows how a tiny library can count words, make slugs and estimate reading time. "
    "Reuse the functions in your own project. OpenWork tools stay simple and local."
)


def main() -> int:
    print("TextKit demo")
    print("=" * 40)
    for key, value in textkit.stats(SAMPLE).items():
        print(f"{key:<16} {value}")
    print("\nSummary:")
    print(textkit.summarize(SAMPLE))
    print("\nTop words:")
    for word, count in textkit.top_words(SAMPLE):
        print(f"  {word:<12} {count}")
    print("\nSlug examples:")
    for title in ("My First OpenWork App", "  Hello, World!  ", "???"):
        print(f"  {title!r} -> {textkit.slugify(title)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
