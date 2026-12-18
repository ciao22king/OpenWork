# Android root with Magisk

OpenWork works on Android without root. If the phone is rooted with Magisk or
another `su` manager, OpenWork Launcher can also run shell commands, compilers
and Termux tools as root, so the phone works like a Linux machine.

This page explains how to grant root and what changes. The Launcher keeps
working without root, and the bundled OpenWork CLI needs no root for `.ow`
apps.

## Grant root in Magisk

1. Install Magisk and make sure the device is rooted. Open Magisk and check
   that the version and the root status are fine.
2. Open OpenWork Launcher and go to **Settings**.
3. Find the **Root access** card. It shows one of these states:
   - **Root available**: `su` is present, root is not requested yet;
   - **Root granted**: OpenWork Launcher can run commands as root;
   - **Root denied**: Magisk refused the request;
   - **Root not available**: no `su` was found on the device.
4. Tap **Request root access**. Magisk shows its Superuser popup.
5. Tap **Allow** (and keep the grant). The state changes to **Root granted**.
6. Use **Check root again** at any time. To change or revoke the grant, open
   Magisk, **Superuser**, and select OpenWork Launcher.

The request runs `su -c id` and accepts the grant only when the output reports
`uid=0`. OpenWork Launcher looks for `su` in `PATH` and in the usual places:
`/system/bin/su`, `/system/xbin/su`, `/sbin/su`, `/su/bin/su`,
`/debug_ramdisk/su` and `/data/adb/magisk/su`. No extra Android permission is
needed in the manifest.

## Use root in the Launcher

- **Terminal**: open **Terminal** in the menu. The console runs shell commands
  through `sh -c`. On Android, turn on **Run as root (Magisk)** and run a
  command. The first root command can show the Magisk popup; after Allow the
  command runs as root.
- **Shell environment**: root commands get the app `HOME` and `TMPDIR`, and
  the Termux tool folder `/data/data/com.termux/files/usr/bin` is added to
  `PATH`. Tools installed in Termux, such as Python, clang or Rust, work from
  the Launcher.
- **Compile and run**: after root is granted, the Launcher passes `ow check`,
  `ow compile`, `ow run` and package installs through `su`, so the same
  commands work as on Linux. Program arguments and paths are shell-quoted.
- **Runtime install**: when root is granted and Termux is installed, the
  runtime button can call `pkg install` inside Termux as root.

## Without root

Without root, or when root is denied, nothing crashes:

- the Launcher keeps the bundled `libow.so` CLI and runs `.ow` apps normally;
- the shell console still runs normal `sh` commands in the app workspace;
- a command that asks for root shows a clear message: root is not available or
  root access was not granted, and OpenWork still works without root;
- the status card and the sidebar show **Root denied** or **Root not
  available**, with the next step to fix it.

## CLI in Termux

The `ow` command in Termux runs inside the Termux app and needs no root for
normal projects. If a command needs files outside the Termux sandbox, run it
with `su`:

```sh
su -c "ow run app.ow"
```

## Security and compatibility

Root gives full control of the device to the process that holds it. Grant
root only to an OpenWork build you trust, and revoke it in Magisk if you do
not need it.

The Launcher keeps `minSdk 24` and works on [/e/OS](https://e.foundation/) and
Android 10 without Google Play Services. Root support is optional and uses the
standard `su` interface of Magisk and other root managers.
