# OpenWork Launcher

A desktop and Android app for OpenWork. Version 2 has a warm new look, a
first-run tour, a button for every `ow` action and a full **Store** with
categories, search, filters and rich project cards. It validates, compiles
and runs projects with `ow`, installs packages, keeps recent projects,
favorites and an activity log, and installs the CLI, the runtime and the
framework without a terminal. See [docs/launcher.md](../docs/launcher.md) for
the views, the actions, the Store and the example projects.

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
npx tauri android build --apk --split-per-abi
npx tauri android build --apk
```

The Android workflow builds the `ow` CLI and its translator for all four
ABIs, bundles them in the APK as `libow.so` and `libow_translate.so`, builds
signed release APKs in an APK per ABI and a universal APK, and checks the
signature, `minSdk`, `targetSdk`, version and debuggable flag with
`apksigner` and `aapt2`.

When a tag `v*` is pushed (for example `v0.0.3`), the Launcher workflow adds
these files to the `OpenWork v0.0.3` GitHub Release:

- `openwork-launcher-<version>-universal-release.apk`
- `openwork-launcher-<version>-aarch64-release.apk`
- the desktop packages: `.deb`, `.AppImage`, `.exe`, `.dmg`

The Launcher is also packaged as a Flatpak, `io.github.ciao22king.OpenWork`,
with the manifest in [`packaging/flatpak/`](../packaging/flatpak). See
[docs/flatpak.md](../docs/flatpak.md) for the build steps, the permissions
and the update rules inside Flatpak.

For F-Droid the Android project has a `fdroid` product flavor built with
`./gradlew assembleFdroidRelease` after `bash scripts/fdroid-prebuild.sh`.
The F-Droid APK is unsigned (F-Droid signs it), has no
`REQUEST_INSTALL_PACKAGES` permission, does not update itself and says that
updates come from F-Droid. The fastlane metadata is in
[`fastlane/metadata/android/`](../fastlane/metadata/android) and
[docs/fdroid.md](../docs/fdroid.md) has the details and the submission steps.

The CLI binaries from `.github/workflows/release.yml` use stable unzipped
names: `ow-linux-x64`, `ow-windows-x64.exe`, `ow-macos-x64`,
`ow-macos-arm64` and `ow-android-aarch64`. Pushes to `main` upload workflow
artifacts only.

## Release signing key

The release APK is signed with the project key stored in:

- `src-tauri/gen/android/signing/openwork-release.p12` (PKCS12, RSA 4096,
  SHA-256, alias `openwork`, valid for 10000 days)
- `src-tauri/gen/android/signing/release.properties` (keystore path, store
  type and passwords)

`app/build.gradle.kts` reads `signing/release.properties` and assigns the
`release` signing config to the `release` build type, with
`isDebuggable = false`. The release build type leaves R8 off until a release
APK is verified on a device. The key and its passwords are committed on
purpose so every CI run signs with the same key without repository secrets.
`.gitleaks.toml` allowlists only this signing folder. Treat repository write
access as access to the key.

Future updates must use this same key. Android refuses an update signed with
another key (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`). Keep the keystore file
and the passwords, raise `versionCode` (and `versionName` when needed) in
`app/build.gradle.kts`, push a new tag and keep the same asset names. The
signing key can also be moved to GitHub Actions secrets later: decode the
secret into the same `signing/` files in the workflow before the build, and
remove the files from the repository.

## Android notes

The Android release APK runs without root and without Termux. The bundled
`ow` and translator run from the app's read-only native library folder, and
the launcher creates a writable workspace with a sample `hello` project in
the app storage. On first start the picker opens this workspace, so a clean
install can check and run a `.ow` app at once.

The Settings screen downloads the prebuilt CLI for the current system and
architecture directly from the latest GitHub Release (`ow-linux-x64`,
`ow-windows-x64.exe`, `ow-macos-x64`, `ow-macos-arm64`, `ow-android-aarch64`)
and marks it executable, with no zip and no compile step. On Android the
Launcher downloads `ow-android-aarch64` to its app storage and falls back to
the bundled CLI when the sandbox does not allow executing downloaded files.
The framework is bundled with `ow`, so installing the framework only checks
or downloads the CLI. Language runtimes on Android are installed inside
Termux (`pkg install <tool>`); `.ow` apps need no extra runtime.

## Android root (Magisk)

The Launcher detects `su` from Magisk or another root manager and shows the
state in Settings and in the sidebar: Root available, Root granted, Root
denied or Root not available. The **Request root access** button runs
`su -c id`, so Magisk shows its Superuser popup. After Allow, the Launcher
runs `ow` and the Terminal commands through `su`, with the Termux tool folder
in `PATH`. Without root everything still works with the bundled CLI, and a
root-only command shows a clear message instead of crashing. The Terminal page
has a **Run as root (Magisk)** switch. See [docs/android-root.md](../docs/android-root.md)
for the user steps.

## Desktop icons

Installing a GUI package with `ow install` (for example `ow install rust-gui`)
creates a desktop icon and an application menu entry on Linux, Windows and
macOS, with the OpenWork palette. The icon runs `ow launch <name>`, and
`ow uninstall <name>` removes it. The Launcher Store uses the same
`ow install` flow, so the log shows where the icon was created. See
[docs/gui.md](../docs/gui.md) for the paths on each system.

## Termux

`scripts/termux-install.sh` downloads `ow-android-aarch64` from the latest
release into `$PREFIX/bin/ow`, marks it executable and checks its version.
No Rust, Go or C toolchain is needed on the phone.
