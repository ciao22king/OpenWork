# OpenWork updates

OpenWork Launcher checks for a new version in **Settings -> Updates**
(**Impostazioni -> Aggiornamenti**). The same card also has the **Update
automatically** switch, on by default.

## How the check works

- The Launcher reads the latest stable release from
  `https://api.github.com/repos/ciao22king/OpenWork/releases/latest` with a
  `User-Agent: OpenWork-Launcher/<version>` header.
- Only stable `vX.Y.Z` tags are used. Drafts and pre-releases are ignored.
- The installed app version is compared with the latest tag. The installed
  `ow` CLI version is checked too. The card shows **Installed app**,
  **Installed CLI**, **Latest release** and a status pill: Not checked,
  Checking, Up to date, Update available, Check failed.
- **Check for updates** checks again at any time. **Update to vX.Y.Z** starts
  the update. When only the CLI is older, the button says **Update ow CLI**.
- The update also downloads the new `ow` binary for the current system and
  architecture. The framework is bundled with `ow`, so it is updated at the
  same time. On Android the CLI and framework are inside the new APK.

## Automatic updates

When **Update automatically** is on, the Launcher checks in the background
at startup. If a new release is found, it downloads and installs it without
another click. The result and any manual step stay visible in the Updates
card. Turn the switch off to check and update only with the buttons. The
setting is saved with the other Launcher settings (`autoUpdate`, default
`true`).

## Linux Mint and Ubuntu (`.deb`)

1. The Launcher selects `OpenWork.Launcher_<version>_amd64.deb` from the
   release.
2. It downloads the package to the Launcher cache folder.
3. It runs `dpkg -i` through `pkexec`, or `sudo -n` when no graphical
   elevation prompt is available. Linux Mint asks for your password in the
   system dialog.
4. When the install finishes, open OpenWork Launcher again to use the new
   version. The new `ow` binary is written to `~/.local/bin/ow` or the
   current `ow` path when it is writable.
5. If no elevation tool is available, the card shows the saved `.deb` path
   and the command `sudo dpkg -i <path>`.

## Linux (`.AppImage`)

The Launcher recognises an AppImage from the `APPIMAGE` variable or from the
running file name. It downloads the new `OpenWork.Launcher_<version>_amd64.AppImage`
and replaces the running file through a temporary file and a rename. No
password is needed when the AppImage is in your home folder; otherwise the
Launcher tries `pkexec` or `sudo`. Open the AppImage again after the update.

## Linux (Flatpak)

The Launcher recognises Flatpak from `/.flatpak-info` or `FLATPAK_ID`. In
Flatpak it never updates itself: `dpkg`, `pkexec` and the AppImage
replacement are not used. OpenWork Launcher updates come from Flathub
(or from your software center). The Settings Updates card still compares
the installed Launcher, the `ow` CLI and the latest release. When a new
release exists, the card says to update Launcher from Flathub and offers
**Update ow CLI** when the CLI is older. The new `ow` binary and its
bundled framework are installed in `~/.local/bin/ow` on the host, which
the Launcher reaches through `--filesystem=host`. Automatic updates in
Flatpak only update the CLI and the framework.

## Android (F-Droid)

The F-Droid build of OpenWork Launcher is compiled with the `fdroid` product
flavor (`OW_FDROID=1` at build time). In this build the Launcher never
downloads or installs APKs: it has no `REQUEST_INSTALL_PACKAGES` permission
and no update `FileProvider`. OpenWork Launcher, the `ow` CLI and the
framework are bundled in the APK and update together from F-Droid. The
Settings Updates card still compares the installed Launcher, the `ow` CLI
and the latest GitHub release; when a new release exists, it says to update
OpenWork Launcher from F-Droid. The automatic update switch is hidden and
automatic checks only show the status. The GitHub release APKs keep the
signed flavor and the in-app updater described above.

## Linux (binary)

When the Launcher runs as a plain binary (for example from a development
build), the update downloads the new `ow-linux-x64` binary to the OpenWork
bin folder and copies over the current CLI file when it is writable. The
card shows the result.

## Windows (`.exe`)

The Launcher downloads `OpenWork.Launcher_<version>_x64-setup.exe` and runs
the NSIS installer silently (`/S`). If silent mode does not finish, it opens
the installer window and the card says **Follow the installer**. Open
OpenWork Launcher again after the setup. The new `ow-windows-x64.exe` is
placed in `%LOCALAPPDATA%\Programs\OpenWork\ow.exe` or over the current
`ow.exe` when it is writable.

## macOS (`.dmg`)

The Launcher downloads `OpenWork.Launcher_<version>_aarch64.dmg`, mounts it
with `hdiutil`, and copies the `.app` bundle to Applications. If macOS asks
for permission, it uses the system password dialog. If the copy is not
possible, it opens the `.dmg` and asks you to drag the app to Applications.
After the update open the app again. The new `ow-macos-arm64` or
`ow-macos-x64` binary is installed in `~/.local/bin/ow` or over the current
`ow` path when it is writable.

## Android (APK)

1. The Launcher selects `openwork-launcher-<version>-universal-release.apk`,
   the same signed release APK for every ABI.
2. It downloads the APK to its cache folder and opens the Android package
   installer with a `content://` link from the app FileProvider.
3. Android asks you to allow **OpenWork Launcher** to install unknown apps
   the first time. Allow it, then tap **Install**. If the installer did not
   open, the card shows where the APK was saved so you can open it from the
   Files app.
4. The new APK contains the new `ow` CLI and translator. Open the app again
   when the install finishes.

## When there is no network or no permission

- No network, DNS failure or a GitHub error: the status becomes **Check
  failed** and the card shows the error. The rest of the Launcher keeps
  working.
- Missing permission for the system installer: the update file stays in the
  cache folder and the card shows the path and the exact command or step to
  finish. On Android the card explains what to allow in the system dialog.

## Missing language tools

Missing tool messages and `ow doctor` / `ow languages` now name the exact
package for the running system. The system is detected at runtime from
`/etc/os-release` on Linux (Linux Mint, Ubuntu and Debian use `apt`; Fedora
uses `dnf`; Arch uses `pacman`; Alpine uses `apk`), from the Termux prefix on
Android, from macOS (`brew`) and from Windows (`winget`, or `choco` when
`winget` is not present).

Examples on Linux Mint:

- Python: `sudo apt install python3`
- Node.js: `sudo apt install nodejs`
- PHP: `sudo apt install php-cli`
- Java: `sudo apt install default-jdk`
- .NET: `sudo apt install dotnet-sdk-8.0`
- Go: `sudo apt install golang-go`
- C and C++: `sudo apt install build-essential`
- Lua: `sudo apt install lua5.4`
- R: `sudo apt install r-base-core`
- Elixir: `sudo apt install elixir`
- Ruby: `sudo apt install ruby`

TypeScript prints `sudo apt install nodejs npm && sudo npm install -g
typescript`. The same hint appears in `ow doctor`, `ow languages`, `ow info`,
the error messages of `ow run`, `ow compile`, `ow check`, and the language
list in Launcher Settings.
