# OpenWork Launcher on Flatpak

OpenWork Launcher is published as the Flatpak
`io.github.ciao22king.OpenWork`. The packaging files live in
[`packaging/flatpak/`](../packaging/flatpak).

## What the Flatpak contains

- OpenWork Launcher, built from source at the commit pinned in the
  manifest, with the frontend built by Vite and the Rust side by Cargo.
- The AppStream metadata, the desktop entry, the SVG icon, and the
  `LICENSE`, `NOTICE` and `THIRD_PARTY_NOTICES.md` files (in
  `/app/share/licenses/io.github.ciao22king.OpenWork/`).
- Runtime: `org.gnome.Platform` 51, which provides WebKitGTK 4.1 for the
  Tauri window. Build extensions:
  `org.freedesktop.Sdk.Extension.rust-stable` and
  `org.freedesktop.Sdk.Extension.node22`.

All dependencies are compiled from source. `cargo-sources.json` vendors
the Rust crates and `node-sources.json` provides the npm cache, so the
build runs offline. No prebuilt OpenWork binary and no prebuilt third-party
binary is downloaded by the manifest.

## Permissions and why they are needed

| Permission | Reason |
| --- | --- |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | Show the window on Wayland or X11. |
| `--device=dri` | GPU rendering for WebKitGTK. |
| `--share=network` | Check the latest release on GitHub, download the `ow` CLI and install packages. |
| `--filesystem=host` | Read and write the projects the user opens, and reach `~/.local/bin` where `ow` is installed on the host. |
| `--talk-name=org.freedesktop.Flatpak` | Run `ow`, the language tools and the host package manager outside the sandbox with `flatpak-spawn --host`. |

## How the Launcher behaves inside Flatpak

The Launcher detects Flatpak at runtime from `/.flatpak-info` and the
`FLATPAK_ID` variable.

- **Host commands**: the sandbox does not contain `ow`, the language tools
  or the host package manager. The Launcher runs them on the host with
  `flatpak-spawn --host`, passes the project folder with
  `--directory=<folder>`, and keeps the color settings with `--env` and
  `--unset-env`. The Terminal page runs commands on the host too.
- **Missing permission**: if the `org.freedesktop.Flatpak` permission is
  missing, `flatpak-spawn --host` fails. The Launcher then shows a clear
  message that names the permission and how to enable it (Flatseal:
  Session Bus -> `org.freedesktop.Flatpak`). It does not crash.
- **Installing a language tool**: the Packages and Settings install actions
  call the host package manager through `flatpak-spawn --host` and
  `pkexec` or `sudo`. Nothing is installed inside the sandbox.
- **Updates**: OpenWork Launcher does not update itself. Inside Flatpak
  the install kind is `flatpak`, so the Launcher never runs `dpkg`,
  `pkexec` or any self-update step. New Launcher versions arrive from
  Flathub. The Settings **Updates** card stays: **Check for updates**
  compares the installed Launcher, the `ow` CLI and the latest release,
  and when the app is older it says to update from Flathub. **Update ow
  CLI** and automatic updates still install the new `ow` binary and the
  bundled framework into `~/.local/bin/ow` on the host.

## Build locally

Add the Flathub remote, then install `flatpak-builder`, the GNOME 51
runtime and SDK, and the two SDK extensions. GNOME 51 is built on
freedesktop-sdk 26.08, so the extensions use the `26.08` branch:

```sh
flatpak remote-add --if-not-exists --user flathub \
  https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub \
  org.gnome.Platform//51 org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08 \
  org.freedesktop.Sdk.Extension.node22//26.08
```

Use `flatpak-builder` 1.4.6 or newer, because the build passes
`--compose-url-policy=full` and `--mirror-screenshots-url` to mirror the
screenshots to Flathub, as the Flathub builders do. Debian and Ubuntu
24.04 ship an older version, so build flatpak-builder 1.4.12 from source
there (the CI workflow does this). Build the app from the repository root;
the build installs the binary in `build-dir` and exports it to `repo/`:

```sh
flatpak-builder --user --force-clean --disable-rofiles-fuse \
  --install-deps-from=flathub \
  --mirror-screenshots-url=https://dl.flathub.org/media \
  --compose-url-policy=full \
  --repo=repo build-dir packaging/flatpak/io.github.ciao22king.OpenWork.yml
flatpak --user install --reinstall repo io.github.ciao22king.OpenWork
```

Run it:

```sh
flatpak run io.github.ciao22king.OpenWork
```

Check the manifest and the metadata with the Flathub linter:

```sh
flatpak run --command=flatpak-builder-lint org.flatpak.Builder \
  manifest packaging/flatpak/io.github.ciao22king.OpenWork.yml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder \
  appstream packaging/flatpak/io.github.ciao22king.OpenWork.metainfo.xml
```

The GitHub Actions workflow `.github/workflows/flatpak.yml` runs the same
linter, validates the desktop file, and builds the Flatpak on every push
that changes the packaging or the Launcher.

## Update the packaging for a new release

1. Bump the version in `launcher/package.json`,
   `launcher/src-tauri/Cargo.toml`, `launcher/src-tauri/tauri.conf.json`
   and the metainfo `releases` entry.
2. Point the manifest `type: archive` source to the new commit on `main`:
   set the `url` to
   `https://github.com/ciao22king/OpenWork/archive/<commit>.tar.gz` and
   the `sha256` to the checksum of that tarball (`curl -L <url> |
   sha256sum`). The manifest uses an archive and not `type: git` because
   the repository uses SHA-256 Git objects, which flatpak-builder's git
   source cannot fetch.
3. Regenerate the vendored sources when `Cargo.lock` or
   `package-lock.json` changed (see
   [`packaging/flatpak/README.md`](../packaging/flatpak/README.md)).
4. Run the Flatpak workflow and check that it is green.

## Flathub submission

The submission follows the current Flathub process:
<https://docs.flathub.org/docs/for-app-authors/submission>.

1. Fork `flathub/flathub` (all branches, not only `master`).
2. Check out the `new-pr` branch and create a branch for the app.
3. Copy `io.github.ciao22king.OpenWork.yml`,
   `io.github.ciao22king.OpenWork.metainfo.xml`,
   `io.github.ciao22king.OpenWork.desktop`,
   `io.github.ciao22king.OpenWork.svg`, `cargo-sources.json`,
   `node-sources.json` and `flathub.json` from `packaging/flatpak/` to
   the root of the fork. The manifest reads the MetaInfo, desktop and
   icon files from its own folder.
4. Push the branch and open a pull request against the **`new-pr`** base
   branch with the title `Add io.github.ciao22king.OpenWork`.
5. Describe the app id, the upstream repository, the Apache-2.0 license,
   the real screenshots in `docs/screenshots/`, and the reason for each
   permission.

Flathub moderators review each request by hand; the review can take
several days. After approval, Flathub creates the `flathub/io.github.ciao22king.OpenWork`
repository and further updates are sent there.
