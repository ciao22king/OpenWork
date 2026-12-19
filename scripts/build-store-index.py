#!/usr/bin/env python3
"""Build the OpenWork Store index and preview cards from packages/*/package.toml.

Outputs:
  docs/store/index.json
  docs/store/screenshots/<name>.svg
  launcher/public/store/screenshots/<name>.svg
"""
import html
import json
import os
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGES = ROOT / "packages"
DOCS_STORE = ROOT / "docs" / "store"
PUBLIC_STORE = ROOT / "launcher" / "public" / "store"

PREVIEW_LINES = {
    "hello": ["$ ow install hello", "running `hello.ow`...", "Hello from the hello package!"],
    "clock": ["$ ./clock.sh", "2026-12-19 17:00:00 UTC", "2026-12-19 18:00:00 CET"],
    "json": ["$ echo '{\"open\":\"work\"}' | ./json.sh", "{", "  \"open\": \"work\"", "}"],
    "tree": ["$ ./tree.sh", ".", "  docs/", "  packages/", "  README.md"],
    "rust-gui": ["OpenWork Atelier", "paint  dabs: 42  palette: paper clay honey olive", "SPRINKLE  CLEAR"],
    "maze": ["$ ./run.sh --solve", "|#S......# #|", "|#######.# #|", "|#     #...#|"],
    "csv-insights": ["$ ./run.sh --demo", "CSV Insights - sample.csv", "6 rows, 5 columns", "stars  min: 22  max: 128"],
    "chiptune": ["$ ./run.sh --out tune.wav", "tempo: 140 bpm  duty: 0.50", "wrote 141750 samples (6.43 s)", "file: tune.wav"],
    "flashcards": ["$ ./run.sh --list", "1. What does the .ow extension contain?", "   An OpenWork wrapper with a project entry."],
    "snippet-vault": ["$ ./run.sh search json", "1 matches for 'json'", "3. Pretty-print JSON from stdin"],
    "fractal": ["$ ./run.sh --shade", "............,:  ....", ".........,:;+*?#@ ...", "Try: --zoom 0.4 --cx -0.743"],
    "textkit": ["TextKit demo", "words            40", "reading_minutes  1", "slug  openwork-helps-you-build"],
    "pixel-board": ["Pixel Board is ready:", "http://127.0.0.1:8137", "draw  undo  clear  save PNG"],
}

ACCENT = {
    "Games": "#5B7A52",
    "Utilities": "#B4553A",
    "Graphics": "#D3913C",
    "Music": "#8E5A9E",
    "Education": "#3F7C85",
    "Development": "#6B5B95",
    "Demo": "#B4553A",
}


def parse_toml(path: Path) -> dict:
    data = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        data[key.strip()] = value.strip().strip('"')
    return data


def split_list(value: str) -> list:
    return [item.strip() for item in value.split(",") if item.strip()]


def folder_size(directory: Path, names: list) -> int:
    total = 0
    for name in names:
        path = directory / name
        if path.is_file():
            total += path.stat().st_size
        elif path.is_dir():
            for item in path.rglob("*"):
                if item.is_file():
                    total += item.stat().st_size
    return total


def preview_svg(entry: dict) -> str:
    accent = ACCENT.get(entry["category"], "#B4553A")
    lines = PREVIEW_LINES.get(entry["name"], [entry["description"]])
    text_lines = "\n".join(
        f'<text x="34" y="{150 + index * 40}" class="mono" font-size="20" fill="{"#FBF7F2" if index == 0 else "#E7DCCF"}">{html.escape(line)}</text>'
        for index, line in enumerate(lines)
    )
    tags = "  ".join(entry["tags"][:3]).upper()
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400" role="img" aria-label="{html.escape(entry['displayName'])} preview">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#FFFDF9"/>
      <stop offset="1" stop-color="#F6EDE2"/>
    </linearGradient>
  </defs>
  <rect width="640" height="400" fill="url(#bg)"/>
  <circle cx="560" cy="54" r="70" fill="{accent}" opacity="0.13"/>
  <circle cx="604" cy="338" r="92" fill="#D3913C" opacity="0.12"/>
  <rect x="28" y="28" width="584" height="344" rx="22" fill="#FFFFFF" stroke="#E7DCCF" stroke-width="2"/>
  <rect x="28" y="28" width="584" height="76" rx="22" fill="{accent}"/>
  <rect x="28" y="82" width="584" height="22" fill="{accent}"/>
  <circle cx="58" cy="66" r="9" fill="#FBF7F2" opacity="0.85"/>
  <circle cx="86" cy="66" r="9" fill="#FBF7F2" opacity="0.55"/>
  <circle cx="114" cy="66" r="9" fill="#FBF7F2" opacity="0.35"/>
  <text x="146" y="74" font-family="DejaVu Sans, sans-serif" font-size="23" font-weight="700" fill="#FFFFFF">{html.escape(entry['displayName'])}</text>
  <rect x="34" y="124" width="572" height="218" rx="16" fill="#241C16"/>
  {text_lines}
  <text x="40" y="366" font-family="DejaVu Sans, sans-serif" font-size="14" fill="#7A6A5C">{html.escape(entry['category'])} · {html.escape(entry['language'])} · {html.escape(entry['type'])}</text>
  <text x="600" y="366" text-anchor="end" font-family="DejaVu Sans, sans-serif" font-size="13" fill="#9A8A7C">{html.escape(tags)}</text>
</svg>
'''


LANGUAGE_BY_SUFFIX = {
    ".sh": "Shell",
    ".ow": "OpenWork",
    ".rs": "Rust",
    ".py": "Python",
    ".js": "JavaScript",
    ".mjs": "JavaScript",
    ".go": "Go",
}


def main() -> int:
    entries = []
    for directory in sorted(p for p in PACKAGES.iterdir() if (p / "package.toml").is_file()):
        fields = parse_toml(directory / "package.toml")
        name = fields.get("name", directory.name)
        files = split_list(fields.get("files", ""))
        entry_path = fields.get("entry", "")
        language = fields.get("language", "")
        if not language:
            language = LANGUAGE_BY_SUFFIX.get(Path(entry_path).suffix.lower(), "")
        entry = {
            "name": name,
            "displayName": fields.get("display_name", name),
            "version": fields.get("version", "1.0.0"),
            "description": fields.get("description", ""),
            "author": fields.get("author", "OpenWork"),
            "language": language,
            "kind": fields.get("kind", "cli"),
            "type": fields.get("type", fields.get("kind", "cli")),
            "category": fields.get("category", "Utilities"),
            "tags": split_list(fields.get("tags", "")),
            "license": fields.get("license", "Apache-2.0"),
            "homepage": fields.get("homepage", "https://github.com/ciao22king/OpenWork"),
            "entry": entry_path,
            "files": files,
            "size": folder_size(directory, files) if files else 0,
            "screenshot": f"store/screenshots/{name}.svg",
            "sourcePath": f"packages/{name}",
        }
        entries.append(entry)

    DOCS_STORE.mkdir(parents=True, exist_ok=True)
    screenshots = DOCS_STORE / "screenshots"
    screenshots.mkdir(parents=True, exist_ok=True)
    public_shots = PUBLIC_STORE / "screenshots"
    public_shots.mkdir(parents=True, exist_ok=True)
    for entry in entries:
        svg = preview_svg(entry)
        (screenshots / f"{entry['name']}.svg").write_text(svg, encoding="utf-8")
        (public_shots / f"{entry['name']}.svg").write_text(svg, encoding="utf-8")

    index = {
        "schema": 1,
        "updated": "2026-12-19",
        "categories": ["Games", "Utilities", "Graphics", "Music", "Education", "Development", "Demo"],
        "packages": entries,
    }
    (DOCS_STORE / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
    shutil.copyfile(DOCS_STORE / "index.json", PUBLIC_STORE / "index.json")
    print(f"Wrote {len(entries)} packages to docs/store/index.json and preview screenshots")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
