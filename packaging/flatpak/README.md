# OpenWork Launcher Flatpak

This folder holds the Flatpak packaging of OpenWork Launcher for Flathub.

Files:

- `io.github.ciao22king.OpenWork.yml`: the Flatpak manifest.
- `io.github.ciao22king.OpenWork.metainfo.xml`: AppStream metadata.
- `io.github.ciao22king.OpenWork.desktop`: the desktop entry.
- `io.github.ciao22king.OpenWork.svg`: the application icon.
- `flathub.json`: the Flatpak is built for `x86_64` only for now, because
  the prebuilt Linux `ow` CLI release asset exists only for that
  architecture.
- `cargo-sources.json`: vendored Rust crates, generated from
  `launcher/src-tauri/Cargo.lock`.
- `node-sources.json`: npm cache for the frontend build, generated from
  `launcher/package-lock.json`.

The manifest uses `org.gnome.Platform` 51 (with WebKitGTK 4.1), the
`org.freedesktop.Sdk.Extension.rust-stable` and
`org.freedesktop.Sdk.Extension.node22` SDK extensions. The Flatpak build
compiles OpenWork Launcher from the source tarball of a pinned commit of
`ciao22king/OpenWork` (with a SHA-256 checksum); no prebuilt OpenWork
binary is downloaded. The archive source is used because the repository
uses SHA-256 Git objects, which flatpak-builder's git source cannot
fetch.

## Permissions

- `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`,
  `--device=dri`: show the Tauri window with WebKitGTK and GPU rendering.
- `--share=network`: check GitHub releases, download the `ow` CLI and
  install packages.
- `--filesystem=host`: read and write the projects the user opens, and
  reach `~/.local/bin` where `ow` lives on the host.
- `--talk-name=org.freedesktop.Flatpak`: run `ow`, the language tools and
  the host package manager outside the sandbox with `flatpak-spawn --host`.
  The sandbox cannot install system packages, and the host tools are not
  available inside it. If the permission is missing, the Launcher shows a
  clear error with the Flatseal step to enable it.

See [`docs/flatpak.md`](../../docs/flatpak.md) for the build steps, the
runtime behaviour and the update rules.

## Update the generated sources

```sh
python3 flatpak-cargo-generator.py launcher/src-tauri/Cargo.lock \
  -o packaging/flatpak/cargo-sources.json
flatpak-node-generator npm launcher/package-lock.json \
  -o packaging/flatpak/node-sources.json
```

Both scripts come from
<https://github.com/flatpak/flatpak-builder-tools>.

## Submit to Flathub

1. Fork `flathub/flathub` (keep all branches) and check out the `new-pr`
   branch.
2. Create a branch, for example `io.github.ciao22king.OpenWork`.
3. Copy these seven files to the root of the fork:
   `io.github.ciao22king.OpenWork.yml`,
   `io.github.ciao22king.OpenWork.metainfo.xml`,
   `io.github.ciao22king.OpenWork.desktop`,
   `io.github.ciao22king.OpenWork.svg`, `cargo-sources.json`,
   `node-sources.json` and `flathub.json`. The manifest reads the
   MetaInfo, desktop and icon files from its own folder.
4. Commit, push, and open a pull request against the `new-pr` base branch
   (not `master`) with the title
   `Add io.github.ciao22king.OpenWork`.
5. In the description, list the app id, the upstream repository, the
   Apache-2.0 license, and why each permission is needed (use the
   Permissions section above).

Flathub moderators review the request manually; approval can take days.
