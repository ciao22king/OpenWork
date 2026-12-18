# Install OpenWork

## Prebuilt binaries (GitHub Releases)

Each release carries direct binaries for the CLI:

- `ow-linux-x64`
- `ow-windows-x64.exe`
- `ow-macos-x64`
- `ow-macos-arm64`
- `ow-android-aarch64`

Download the file for your system, make it executable on Linux and macOS
(`chmod +x ow-linux-x64`), and run it. On Windows rename it to `ow.exe` or
keep the name and add its folder to PATH. The release also carries the
OpenWork Launcher for desktop (`.deb`, AppImage, `.exe`, `.dmg`) and the
signed Android APKs (`openwork-launcher-<version>-universal-release.apk` and
`openwork-launcher-<version>-aarch64-release.apk`).

## winget (Windows)

```sh
winget install Ciao22king.OpenWork
```

The manifest in `packaging/winget` tracks the 0.0.2 direct
`ow-windows-x64.exe` asset.

## Scoop (Windows)

```powershell
scoop install https://raw.githubusercontent.com/ciao22king/OpenWork/main/packaging/scoop/openwork.json
```

The manifest in `packaging/scoop` tracks the 0.0.2 direct
`ow-windows-x64.exe` asset.

## Homebrew (macOS and Linux)

```sh
brew tap ciao22king/openwork
brew install openwork
```

## Termux (Android)

```sh
curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/scripts/termux-install.sh | sh
```

The script installs `ow-android-aarch64` from the latest release.

## Build from source

```sh
git clone https://github.com/ciao22king/OpenWork.git
cd OpenWork
./setup.sh
```
