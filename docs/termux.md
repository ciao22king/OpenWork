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

## Phone-friendly build

`scripts/termux-install.sh` prints a profile line such as
`phone profile: aarch64, 4 cores, 3.6 GB RAM, 9.1 GB free` and adapts the build:

- `jobs` is 1 below 2 GB RAM, 2 below 4 GB, otherwise up to 4 (or `nproc`).
- Release debug info is off, the binary is stripped, and codegen units are 16.
  LTO is not set to fat.
- The build fails early below 1 GB RAM or 3 GB free in `$HOME`.
- `termux-wake-lock` keeps the phone awake; keep it charging.

Flags: `--update` (git pull --ff-only then rebuild), `--jobs N` (override
parallelism). Also `OW_JOBS` env var overrides parallelism.

On a mid-range phone expect roughly 20-40 minutes for the first build.

## If Rust fails with rlib errors

If the build fails with errors like `crate hashbrown required to be available
in rlib format, but was not found in this form` (and the same for
`rustc_demangle`, `cfg_if`, `gimli`, `object`, `memchr`, `panic_unwind`),
the `rust` package and the `rust-std-<arch>-linux-android` package are out
of step, usually after a half-finished `pkg upgrade`. Repair with:

```sh
pkg upgrade -y
pkg install -y rust rust-std-<arch>-linux-android
```

Replace `<arch>` with your device's architecture (`aarch64`, `armv7`,
`x86_64` or `i686`). Then re-run the install script.

## Update

```sh
cd OpenWork
git pull
./setup.sh
```