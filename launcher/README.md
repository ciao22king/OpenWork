# OpenWork Launcher

A desktop and Android app for OpenWork. It validates, compiles and runs
projects with `ow`, lists and installs the repository packages, keeps a
history of recent projects and installs the CLI, the runtime and the
framework without a terminal.

## Run locally

```sh
cd launcher
npm install
npm run tauri dev
```

For the UI in a browser with sample data (no Rust toolchain needed):

```sh
cd launcher
npm run dev
```

## Build

```sh
cd launcher
npx tauri build
npx tauri android build --apk --debug --target aarch64
```

The CI workflow `.github/workflows/launcher.yml` builds the `.deb`,
AppImage, NSIS installer, `.dmg` and Android `.apk`, and uploads them as
workflow artifacts. When a tag `v*` is pushed (for example `v0.0.1`), it
adds those five files to the `OpenWork v0.0.1` GitHub Release next to the
CLI binaries from `.github/workflows/release.yml`. Pushes to `main` upload
artifacts only.

## Android notes

On Android the app needs root (Magisk or another `su` provider) to run `ow`
and the installer in the terminal. The app shows a clear notice when root is
not available. The CLI is installed inside Termux, so Termux must be
installed from F-Droid.
