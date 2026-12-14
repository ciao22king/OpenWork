# Termux (Android)

OpenWork runs on Android through [Termux](https://termux.dev/), a terminal
emulator. Rust sees the target as `target_os = "android"`, and OpenWork treats
it like Linux for paths, separators and the home folder, while using the
Termux `termux-open` helper to open files.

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

Or build from source:

```sh
pkg update
pkg install rust golang clang binutils git
git clone https://github.com/ciao22king/OpenWork.git
cd OpenWork
./setup.sh
ow run examples/hello.ow
```

## Extra packages for interpreters

Install only the ones you need:

```sh
pkg install python nodejs ruby perl php
```

(And the other interpreters you want, such as `dart`, `kotlin` or `swift`,
when available in Termux.)

## Limits

- Build from source only. There is no prebuilt binary because Android links
  against bionic.
- About 2 GB of free space is needed for the Rust, Go and C toolchains plus
  the build.
- `termux-open` is used to open files; it may not be present on every
  device.

## Update

```sh
cd OpenWork
git pull
./setup.sh
```