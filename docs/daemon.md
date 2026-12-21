# OpenWork background daemon (`ow service`)

The `ow` CLI can run a small background daemon that opens `.ow` apps
directly, without the OpenWork Launcher. After `ow register` (see below),
double-clicking a `.ow` file starts the daemon if needed and runs the app
in an isolated session.

## Commands

```text
ow service install      Install the daemon as a permanent user service
ow service uninstall    Remove the service and its files
ow service start        Start the daemon
ow service stop         Stop the daemon
ow service restart      Restart the daemon
ow service status       Show if it is active, pid, since and last error
ow service run          Run the daemon in the foreground
ow open <file.ow>       Open one .ow app through the daemon
```

## What the daemon does

- Listens on a local socket: `$XDG_RUNTIME_DIR/openwork/daemon.sock` on
  Linux (or `~/.openwork/run/daemon.sock` when `XDG_RUNTIME_DIR` is not
  set); a named pipe / TCP loopback fallback is used on Windows.
- Accepts one path per connection and runs `ow run <file>` in a separate
  process, with its own stdout/stderr log files. The GUI of the Launcher is
  not opened.
- Writes to `~/.openwork/logs/daemon.log` with simple rotation (the file is
  renamed to `daemon.log.1` above 1 MB).
- Protects against two copies: `ow service run` exits if a daemon is
  already running (pid file check).

## Install by system

### Linux

- `ow service install` writes a systemd user unit at
  `~/.config/systemd/user/openwork-daemon.service` with `Restart=always`,
  `RestartSec=2` and `WantedBy=default.target`, then runs
  `systemctl --user daemon-reload` and `systemctl --user enable --now`.
- If `systemctl --user` is not available, it falls back to an XDG
  autostart entry (`~/.config/autostart/openwork-daemon.desktop`) plus a
  watchdog script (`~/.local/bin/openwork-daemon-watchdog.sh`) that restarts
  the daemon.
- The daemon starts at login and restarts on crash.

### macOS

- `ow service install` writes a LaunchAgent at
  `~/Library/LaunchAgents/dev.openwork.daemon.plist` with `RunAtLoad` and
  `KeepAlive` set to true, then loads it with `launchctl`.

### Windows

- `ow service install` adds a `Run` value under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` and creates a
  scheduled task `OpenWorkDaemon` that starts at logon.

### Android

- The Launcher may already run a foreground service. The `ow` daemon can
  run there too, but Android may stop background work. Documented limits:
  no automatic restart guarantee, and the daemon runs only while the app or
  the foreground service is alive.

## .ow file association

`ow register` now associates `.ow` files with `ow open`, not with the
Launcher:

- Linux: writes `~/.local/share/applications/openwork-runner.desktop` with
  `MimeType=application/x-openwork-ow;application/x-openwork;` and
  `Exec=ow open %f`, writes the MIME definition, and runs
  `xdg-mime default openwork-runner.desktop application/x-openwork-ow`.
- macOS: the `OpenWork Runner.app` bundle handles `.ow` and runs
  `ow open`.
- Windows: the `OpenWork.ow` ProgID runs `ow open "%1"`.

Double-clicking or choosing "Open with" on a `.ow` file therefore runs the
project directly.

## GUI and CLI apps

- GUI apps open their own window as usual.
- CLI apps run in the daemon session; their output goes to the log files
  under `~/.openwork/logs/`. For a visible terminal, run `ow run` directly
  or use the Launcher.

## Launcher

The Launcher Settings page has a **Background service** card with
**Service status**, **Install service** and **Uninstall service** buttons.
The Environment page still offers **Register .ow files**.

## Logs and status

- Log file: `~/.openwork/logs/daemon.log` (rotated at 1 MB).
- `ow service status` prints `active` or `inactive`, the pid, the start
  time, the socket path and the last error line found in the log.

## Uninstall

`ow service uninstall` removes the unit, plist, task, autostart entry and
watchdog script, and stops the daemon.
