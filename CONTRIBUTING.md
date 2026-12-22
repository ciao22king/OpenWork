# Contributing to OpenWork

Thanks for helping! OpenWork is a Rust framework and runner for
single-file `.ow` apps, with a C logic core, a Go translator, a Tauri
Launcher and a VS Code extension.

## Quick start

```sh
cargo test
cargo build --release
sh scripts/test-cli.sh target/debug/ow
```

- Rust 1.75 or newer, Go 1.21 or newer, and a system C compiler.
- Keep `cargo fmt --all --check` and
  `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  green.
- Docs and changelog entries are in English.
- New behavior needs a test; bug fixes need a regression test.

## Reporting bugs

Use the bug report template and include your OS, the OpenWork version
(`ow --version`), the smallest `.ow` file that reproduces it, and the
full error output.

## Ideas

Feature requests are welcome in the issue tracker. Say what you want to
build with it: real use cases beat abstract wish lists.
