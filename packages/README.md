# OpenWork packages

A package is a small, self-contained project that can be installed with
`ow install <name>`.

## Layout

```
packages/<name>/
  package.toml
  <entry file and other files>
```

## package.toml fields

- `name` (required): package name, must match the folder name.
- `version` (required): version string.
- `description` (required): one-line description.
- `author` (required): author name.
- `entry` (required): the `.ow` file or script to run.
- `homepage` (optional): project home page URL.
- `files` (optional): comma-separated list of package files to download, for
  example `files = "Cargo.toml,Cargo.lock,README.md,src/main.rs"`. Paths are
  relative to the package folder and cannot contain `..`.
- `kind` (optional): `cli` (default) or `gui`. A `gui` package gets a desktop
  icon when it is installed on Linux, Windows or macOS.
- `display_name` (optional): the name shown on the desktop icon and in the
  application menu. Default is `OpenWork <name>`.
- `language` (optional): language shown in the Store, for example `Python`
  or `Rust`. When it is empty the Store index derives it from the entry file.
- `category` (optional): Store category: `Games`, `Utilities`, `Graphics`,
  `Music`, `Education`, `Development` or `Demo`. Default is `Utilities`.
- `type` (optional): Store type: `cli`, `gui`, `web` or `library`. Default is
  the value of `kind`.
- `tags` (optional): comma-separated tags for Store search.
- `license` (optional): license name. Default is `Apache-2.0`.
- `screenshot` (optional): preview image path. The Store index generates a
  preview card for every package.

Only letters, digits, `-` and `_` are allowed in package names.

## How a package runs

`ow install <name>` downloads `package.toml`, the entry file and every file in
`files` into `~/.openwork/packages/<name>`, then runs the entry:

- an entry that ends with `.ow` runs as an OpenWork app;
- an entry that ends with `.rs` in a folder with `Cargo.toml` runs with
  `cargo run --quiet`;
- every other entry runs with `bash`.

When a GUI package is installed, `ow` also creates a desktop icon that starts
it with `ow launch <name>`. `ow uninstall <name>` removes the icon again. See
[docs/gui.md](../docs/gui.md) for the paths on each operating system.

## Packages in the Store

| Package | Category | Type | Language | What it does |
|---|---|---|---|---|
| [`rust-gui`](rust-gui/README.md) | Graphics | gui | Rust | **OpenWork Atelier**: a native paint window with the OpenWork palette, mouse painting, buttons, a counter and a PNG screenshot flag. |
| [`pixel-board`](pixel-board/README.md) | Graphics | web | JavaScript | Local web canvas board served by a small Node HTTP server. |
| [`fractal`](fractal/README.md) | Graphics | cli | Python | ASCII Mandelbrot explorer. |
| [`maze`](maze/README.md) | Games | cli | Python | Maze generator (DFS) and solver (BFS). |
| [`chiptune`](chiptune/README.md) | Music | cli | Python | 8-bit melody synthesizer that writes a WAV file. |
| [`csv-insights`](csv-insights/README.md) | Utilities | cli | Python | CSV profiler with types, ranges, averages and a summary. |
| [`flashcards`](flashcards/README.md) | Education | cli | Python | Study deck with spaced repetition. |
| [`snippet-vault`](snippet-vault/README.md) | Development | cli | Python | Local code snippet vault with tags and search. |
| [`textkit`](textkit/README.md) | Development | library | Python | Text statistics and cleanup library with a demo. |
| [`hello`](hello/README.md) | Demo | cli | Shell | The classic first OpenWork package. |
| [`clock`](clock/README.md) | Utilities | cli | Shell | Prints the current date and time. |
| [`json`](json/README.md) | Development | cli | Shell | Formats and inspects JSON. |
| [`tree`](tree/README.md) | Utilities | cli | Shell | Prints a folder tree. |

Run `python3 scripts/build-store-index.py` after you add or change a package.
It updates `docs/store/index.json` and the preview cards in
`docs/store/screenshots/`, and copies them to `launcher/public/store/` for the
Launcher Store.

## Adding a package

See [CONTRIBUTING.md](CONTRIBUTING.md).
