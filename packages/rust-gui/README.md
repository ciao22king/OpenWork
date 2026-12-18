# rust-gui: OpenWork Atelier

A tiny native desktop app written in Rust. It opens a real window, draws with a
software framebuffer and reacts to the mouse and the keyboard. It is the
showcase package for GUI apps written in Rust with `ow`.

The window uses the warm OpenWork palette: paper `#FBF7F2`, clay `#B4553A`,
honey `#D3913C`, olive `#5B7A52` and ink `#241C16`.

## What you see

- A header and a canvas card with a small starter painting.
- A color card with four swatches: clay, honey, olive and ink.
- A **DABS** counter that counts every brush mark on the canvas.
- Two buttons: **CLEAR** removes the painting, **SPRINKLE** drops confetti in
  all four palette colors.
- Drag on the canvas to paint with the selected color.

Controls: click a swatch (or press `1` to `4`), drag to paint, press `C` to
clear, press `S` to sprinkle, press `Esc` or `Q` to quit.

## Install and run with ow

```sh
ow install --list
ow install rust-gui
```

`ow install rust-gui` downloads the package files into
`~/.openwork/packages/rust-gui`, builds it with Cargo, opens the window and
creates a desktop icon (OpenWork Atelier) on Linux, Windows and macOS. Later,
click that icon or run `ow launch rust-gui` to start the app, and run
`ow uninstall rust-gui` to remove the package and its icon.

To start it again later without downloading:

```sh
cd ~/.openwork/packages/rust-gui
cargo run --release --quiet
```

## Run from this repository

```sh
cargo run --release --manifest-path packages/rust-gui/Cargo.toml
```

On a headless machine start a virtual display first, or save a screenshot of
one frame:

```sh
xvfb-run -a cargo run --release --manifest-path packages/rust-gui/Cargo.toml -- --screenshot atelier.png
```

The app prints a clear message when no display is available.

## Build, test and shortcuts

```sh
cargo build --release --manifest-path packages/rust-gui/Cargo.toml
cargo test --manifest-path packages/rust-gui/Cargo.toml
cargo clippy --manifest-path packages/rust-gui/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path packages/rust-gui/Cargo.toml -- --check
```

The window comes from the small `minifb` crate. All drawing (rounded cards,
circles, brush strokes, the 5x7 bitmap font and the PNG screenshot writer) is
plain Rust in `src/main.rs`, so the package needs no GPU and no system GUI
toolkit beyond X11 (or XWayland) on Linux. On macOS and Windows `minifb` uses
the native window system.

## Files

- `src/main.rs`: app, drawing, input, screenshot writer and unit tests.
- `Cargo.toml` and `Cargo.lock`: the build with pinned dependencies.
- `package.toml`: the OpenWork package manifest.
