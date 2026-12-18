# Termux (Android)

OpenWork runs on Android through [Termux](https://termux.dev/), a terminal
emulator, and through the OpenWork Launcher APK. Rust sees the target as
`target_os = "android"`, and OpenWork treats it like Linux for paths,
separators and the home folder, while using the Termux `termux-open` helper
to open files.

## What works

- `ow check`, `ow run`, `ow compile`, `ow verify` and `ow info` work as on
  Linux.
- All 19 supported languages work once their interpreter is installed with
  `pkg`.

## Install

One-line install:

```sh
curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/scripts/termux-install.sh | sh
```

The script downloads the prebuilt `ow-android-aarch64` binary from the latest
GitHub Release, makes it executable and installs it as `$PREFIX/bin/ow`. It
needs `curl` or `wget` and no Rust, Go or C toolchain. Run it again with
`--update` to download the latest binary. The `--jobs` flag is accepted for
compatibility and does nothing.

You can also download `ow-android-aarch64` from the GitHub Release directly
and copy it to `$PREFIX/bin/ow` with `chmod 755`.

## Launcher APK

The Launcher release APKs (`openwork-launcher-<version>-universal-release.apk`
and `openwork-launcher-<version>-aarch64-release.apk`) include the CLI for
all four Android ABIs and run `.ow` apps without root or Termux. The Launcher
downloads the same direct CLI binaries from the latest GitHub Release in
Settings and keeps the framework bundled with `ow`.

If the phone is rooted with Magisk, the Launcher can also request root and run
shell commands, compilers and Termux tools as root. See
[android-root.md](android-root.md) for the Magisk steps, the Terminal page in
the Launcher and what changes when root is granted or denied.

## Extra packages for interpreters

Install only the ones you need:

```sh
pkg install python nodejs ruby perl php
```

(And the other interpreters you want, such as `dart`, `kotlin` or `swift`,
when available in Termux.)

## Limits

- The prebuilt Android binary is for `aarch64` (64-bit ARM) phones.
- `termux-open` is used to open files; it may not be present on every
  device.
- Build from source is still available in the repository for other
  architectures, but it needs the Rust, Go and C toolchains and several GB
  of free space.

## Update

```sh
curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/scripts/termux-install.sh | sh -s -- --update
```
