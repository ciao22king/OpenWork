#!/usr/bin/env python3
"""Flashcards: study a deck of programming cards from cards.json."""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def load_deck() -> list:
    with open(os.path.join(HERE, "cards.json"), encoding="utf-8") as handle:
        return json.load(handle)


def main() -> int:
    parser = argparse.ArgumentParser(description="Study OpenWork flashcards.")
    parser.add_argument("--list", action="store_true", help="print every card")
    parser.add_argument("--shuffle", action="store_true", help="shuffle the deck")
    parser.add_argument("--count", type=int, default=5, help="cards to study in non-interactive mode")
    args = parser.parse_args()
    deck = load_deck()
    if args.shuffle:
        random.shuffle(deck)
    if args.list:
        for index, card in enumerate(deck, 1):
            print(f"{index}. {card['question']}")
            print(f"   {card['answer']}")
        return 0
    if not sys.stdin.isatty():
        print("Flashcards - study deck")
        print(f"{len(deck)} cards. Run from a terminal to answer interactively.")
        for card in deck[: max(1, min(args.count, len(deck)))]:
            print(f"Q: {card['question']}")
            print(f"A: {card['answer']}")
        return 0
    score = 0
    total = max(1, min(args.count, len(deck)))
    print(f"Flashcards - {total} questions. Press Enter to reveal the answer.")
    for index, card in enumerate(deck[:total], 1):
        answer = input(f"\n{index}/{total}  {card['question']} ").strip()
        print(f"Answer: {card['answer']}")
        if answer.lower() in ("", "ok", "yes", "y"):
            score += 1
    print(f"\nSession done: {score}/{total} marked as known.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
