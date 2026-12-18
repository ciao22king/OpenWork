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

Only letters, digits, `-` and `_` are allowed in package names.

## How a package runs

`ow install <name>` downloads `package.toml`, the entry file and every file in
`files` into `~/.openwork/packages/<name>`, then runs the entry:

- an entry that ends with `.ow` runs as an OpenWork app;
- an entry that ends with `.rs` in a folder with `Cargo.toml` runs with
  `cargo run --quiet`;
- every other entry runs with `bash`.

## Showcase package

| Package | What it shows |
|---|---|
| [`rust-gui`](rust-gui/README.md) | **OpenWork Atelier**: a native Rust paint window with the OpenWork palette, mouse painting, buttons, a counter and a PNG screenshot flag. Run `ow install rust-gui`. |

## Adding a package

See [CONTRIBUTING.md](CONTRIBUTING.md).
