# GUI apps with `ow`

`ow new <folder> --lang <language> --kind gui` creates a project that opens a
window instead of printing to the terminal.

## Supported languages

| Language | GUI toolkit | Notes |
|---|---|---|
| Python | tkinter (built into Python) | Needs a display. On a headless machine `ow run` fails with a clear message. |
| JavaScript | local web page served by Node | Prints the URL; open it in a browser. |
| Rust | minifb native window with a software framebuffer | Needs a display: X11 or XWayland on Linux. On a headless machine `ow run` fails with a clear message. |

Other languages do not have a built-in GUI toolkit, so `--kind gui` fails with a
clear message naming the tool to install.

## Rust GUI projects

`ow new demo --lang rust --kind gui` creates `Cargo.toml`, `main.rs`,
`openwork.toml` with `kind = "gui"`, and `data.txt`. The project opens a native
window with the paper and clay colors of OpenWork and draws a clay dot that
follows a mouse drag.

The window comes from the small `minifb` crate from crates.io, so the first
build needs network access and Cargo. On Linux the generated project uses X11
(or XWayland); it does not need a GPU. On macOS and Windows `minifb` uses the
native window system.

`ow compile demo` records `kind = "gui"`, and `ow run demo.ow` checks for a
display on Unix before it starts Cargo. When `DISPLAY` and `WAYLAND_DISPLAY`
are both empty, `ow run` fails with `no display is available for this GUI app`
and a suggestion to set `DISPLAY` or use a graphical session. The app itself
also prints a clear message if the window cannot be opened.

Set `OW_GUI_SMOKE=1` to close the generated window after five frames and print
`window opened: 480x320`. The CI job `Rust GUI showcase` uses this under Xvfb.

## Showcase package: `rust-gui`

The package in `packages/rust-gui` is a complete Rust GUI showcase. It is a
paint studio called **OpenWork Atelier** with the warm OpenWork palette
(paper `#FBF7F2`, clay `#B4553A`, honey `#D3913C`, olive `#5B7A52`, ink
`#241C16`):

- a canvas with a small starter painting and freehand brush strokes;
- four color swatches (keys `1` to `4`);
- a **DABS** counter;
- a **CLEAR** button (or `C`) and a **SPRINKLE** button (or `S`) that drops
  confetti in all four colors;
- `Esc` or `Q` closes the window.

Install it with the package commands and start it:

```sh
ow install --list
ow install rust-gui
```

The installer reads the optional `files` field of `package.toml`, downloads
every listed file into `~/.openwork/packages/rust-gui`, then runs `cargo run`
in that folder. The same app runs from the repository:

```sh
cargo run --release --manifest-path packages/rust-gui/Cargo.toml
```

On a headless machine it prints a clear message and exits. To save one frame as
PNG under a virtual display:

```sh
xvfb-run -a cargo run --release --manifest-path packages/rust-gui/Cargo.toml -- --screenshot atelier.png
```

The `Rust GUI showcase` CI job builds and tests this package, opens the window
under Xvfb, saves the screenshot as an artifact and checks that the PNG is
valid. The package README has the full controls and test commands.

## Manifest

A project declares its kind in `openwork.toml`:

```toml
kind = "gui"
```

`kind = "cli"` is the default when the file is missing. `ow info` shows the kind
and `ow info --json` includes `"kind"`.
