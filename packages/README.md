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

## Showcase package

| Package | What it shows |
|---|---|
| [`rust-gui`](rust-gui/README.md) | **OpenWork Atelier**: a native Rust paint window with the OpenWork palette, mouse painting, buttons, a counter and a PNG screenshot flag. Run `ow install rust-gui`. |

## Adding a package

See [CONTRIBUTING.md](CONTRIBUTING.md).
