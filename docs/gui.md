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
in that folder. Because the manifest says `kind = "gui"` and
`display_name = "OpenWork Atelier"`, it also creates a desktop icon that starts
the app with `ow launch rust-gui`. The same app runs from the repository:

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

## Desktop icon for GUI packages

When `ow install <name>` installs a package whose `package.toml` has
`kind = "gui"`, `ow` creates an icon that starts the app with
`ow launch <name>`. The icon uses the OpenWork palette: paper `#FBF7F2`, clay
`#B4553A`, honey `#D3913C`, olive `#5B7A52` and ink `#241C16`.

- **Linux**: `ow` writes a `.desktop` entry in
  `~/.local/share/applications/openwork-<name>.desktop` and a clickable copy on
the Desktop folder (`XDG_DESKTOP_DIR` from `~/.config/user-dirs.dirs` when it
is set, otherwise `~/Desktop`). It also writes the SVG and PNG icons under
  `~/.local/share/icons/hicolor/`. The desktop file is marked executable and,
when `gio` is present, trusted. When the desktop folder cannot be written,
  the app menu entry stays and the installer prints what to copy where.
- **Windows**: `ow` creates shortcuts on the Desktop and in the Start Menu
  Programs folder with PowerShell. The icon is stored in
  `%LOCALAPPDATA%\OpenWork\icons\openwork-<name>.ico`. When PowerShell or the
  policy blocks the shortcut, the installer prints how to create it by hand:
  a shortcut to `ow.exe` with the arguments `launch <name>`.
- **macOS**: `ow` creates an app bundle `~/Desktop/<display name>.app` with
  `Info.plist`, a launcher script and `icon.icns`. Finder can ask for
  confirmation the first time: right-click the icon and choose Open.
- **Android**: phones do not have a desktop. The Launcher keeps its own home
  screen icon; installing a package does not add a second home screen shortcut.

The `ow launch <name>` command runs an installed package and refreshes its
desktop icon when needed, so a shortcut always works after an update.
`ow uninstall <name>` removes the icon and the menu entry with the package.
The Launcher Packages page calls the same `ow install` flow, so its log shows
the icon paths too.

## Manifest

A project declares its kind in `openwork.toml`:

```toml
kind = "gui"
```

`kind = "cli"` is the default when the file is missing. `ow info` shows the kind
and `ow info --json` includes `"kind"`.
