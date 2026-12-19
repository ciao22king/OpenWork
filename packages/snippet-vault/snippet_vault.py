#!/usr/bin/env python3
"""Snippet Vault: keep reusable code snippets in a local JSON file."""
import argparse
import json
import os
import sys
import time

DEFAULT_DEMOS = [
    {
        "title": "List files recursively",
        "language": "python",
        "tags": ["files"],
        "code": "from pathlib import Path\nfor p in Path('.').rglob('*'):\n    print(p)",
    },
    {
        "title": "Start a local web server",
        "language": "shell",
        "tags": ["web"],
        "code": "python3 -m http.server 8000",
    },
    {
        "title": "Pretty-print JSON from stdin",
        "language": "shell",
        "tags": ["json"],
        "code": "python3 -m json.tool",
    },
]


def vault_path() -> str:
    custom = os.environ.get("SNIPPET_VAULT_PATH")
    return custom or os.path.join(os.path.expanduser("~"), ".snippet-vault.json")


def load() -> list:
    path = vault_path()
    if not os.path.isfile(path):
        return []
    try:
        with open(path, encoding="utf-8") as handle:
            data = json.load(handle)
        return data if isinstance(data, list) else []
    except (OSError, json.JSONDecodeError):
        return []


def save(items: list) -> None:
    path = vault_path()
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(items, handle, indent=2)
        handle.write("\n")


def show(item: dict) -> None:
    tags = ", ".join(item.get("tags", [])) or "-"
    print(f"# {item['title']}  [{item.get('language', 'text')}]  tags: {tags}")
    for line in item.get("code", "").splitlines():
        print(f"    {line}")
    print()


def main() -> int:
    parser = argparse.ArgumentParser(description="Local code snippet vault.")
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("list", help="print every snippet")
    search = sub.add_parser("search", help="search title, language, tags and code")
    search.add_argument("word")
    show_cmd = sub.add_parser("show", help="print one snippet by number")
    show_cmd.add_argument("number", type=int)
    add = sub.add_parser("add", help="add a snippet")
    add.add_argument("title")
    add.add_argument("--language", default="text")
    add.add_argument("--tags", default="")
    add.add_argument("--code", default="", help="code; read from stdin when empty")
    remove = sub.add_parser("remove", help="remove one snippet by number")
    remove.add_argument("number", type=int)
    sub.add_parser("seed", help="restore the demo snippets")
    args = parser.parse_args()

    items = load()
    command = args.command or "list"
    if command == "seed":
        titles = {item["title"] for item in items}
        for demo in DEFAULT_DEMOS:
            if demo["title"] not in titles:
                items.append({**demo, "created": int(time.time())})
        save(items)
        print(f"Vault has {len(items)} snippets: {vault_path()}")
        return 0
    if not items and command in ("list", "search", "show"):
        print("The vault is empty. Run `run.sh seed` for demo snippets or `run.sh add`.")
        return 0
    if command == "list":
        print(f"{len(items)} snippets in {vault_path()}")
        for index, item in enumerate(items, 1):
            tags = ", ".join(item.get("tags", []))
            print(f"{index:>2}. {item['title']}  [{item.get('language', 'text')}]  {tags}")
        return 0
    if command == "search":
        needle = args.word.lower()
        matches = [
            (index, item)
            for index, item in enumerate(items, 1)
            if needle in json.dumps(item).lower()
        ]
        print(f"{len(matches)} matches for '{args.word}'")
        for index, item in matches:
            print(f"{index:>2}. {item['title']}  [{item.get('language', 'text')}]")
        return 0
    if command == "show":
        if 1 <= args.number <= len(items):
            show(items[args.number - 1])
            return 0
        print(f"No snippet {args.number}. Use `list` to see the numbers.")
        return 1
    if command == "add":
        code = args.code
        if not code:
            code = "" if sys.stdin.isatty() else sys.stdin.read()
        if not code.strip():
            print("Add code with --code 'print(1)' or pipe it on stdin.")
            return 1
        tags = [tag.strip() for tag in args.tags.split(",") if tag.strip()]
        items.append(
            {
                "title": args.title,
                "language": args.language,
                "tags": tags,
                "code": code.rstrip("\n"),
                "created": int(time.time()),
            }
        )
        save(items)
        print(f"Saved '{args.title}'. Vault has {len(items)} snippets.")
        return 0
    if command == "remove":
        if not 1 <= args.number <= len(items):
            print(f"No snippet {args.number}.")
            return 1
        removed = items.pop(args.number - 1)
        save(items)
        print(f"Removed '{removed['title']}'. Vault has {len(items)} snippets.")
        return 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
