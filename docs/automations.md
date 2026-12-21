# Automations: scheduling, notifications, history, reports, crash reports

OpenWork can run an app on a schedule, notify you when it finishes,
and keep a record of every run. The background daemon (`ow service`)
is the engine for all of it; this page says exactly what runs where,
what is stored, and what is not promised.

## Scheduling

```sh
ow schedule add backup.ow --daily 09:00
ow schedule add report.ow --weekly mon 08:30 --notify always
ow schedule add sync.ow --every 1h --timeout 10m -- --full
ow schedule add cleanup.ow --cron "0 9 * * 1" --missed run-once
ow schedule list [--json]
ow schedule remove|enable|disable|run-now <id>
ow schedule install
```

- One of `--every <duration>` (`30s`, `5m`, `1h`, `1d`; minimum
  `10s`), `--daily HH:MM`, `--weekly <day> HH:MM`, or
  `--cron "<5 fields>"`. Cron is the classic
  `minute hour day-of-month month day-of-week` with lists, ranges,
  steps (`*/15`, `9-17/2`) and names (`mon`, `jan`); when both day
  fields are restricted, either matching is enough, as in classic
  cron. The parser is hand-written and validated at `add` time.
- Times are **local time**. The UTC offset, including daylight
  saving, is asked from the operating system for each candidate
  time, so the rules are the system's, not a table OpenWork ships.
  A wall-clock time inside a spring-forward gap does not exist and
  that day's run is skipped; an ambiguous fall-back time runs at
  its first occurrence. `OW_TZ_OFFSET_MINUTES` pins the offset
  (used by the tests). If the system cannot report an offset,
  schedules fall back to UTC.
- Schedules are stored in `~/.openwork/schedules.tsv`
  (`OW_HOME` moves the folder), with the app's absolute path and
  the arguments after `--`.
- **The daemon runs them.** `ow schedule install` installs the
  daemon through the operating system's own mechanism — a systemd
  user unit on Linux, a launchd LaunchAgent on macOS, autostart
  plus a scheduled task on Windows, the same install as
  `ow service install`. There is no separate cron/Task Scheduler
  entry per schedule: one daemon, one place to look
  (`ow service status`, `~/.openwork/logs/daemon.log`). If the
  daemon is not running, `ow schedule add` and `list` say so, and
  nothing fires until it is.
- **Missed runs**: if the machine was asleep or the daemon was
  down when a run came due (more than five minutes late), the
  default `--missed skip` records a `skipped-missed` history entry
  and moves to the next slot. `--missed run-once` runs it once as
  soon as the daemon is back, then resumes the schedule. Missed
  slots never burst: at most one catch-up run.
- **Overlap**: if the previous run of the same schedule is still
  active, the new one is skipped and recorded as
  `skipped-overlap`. A marker file under `~/.openwork/run/` makes
  this hold across processes; a marker whose process is gone is
  stale and taken over.
- **Timeout**: each run is stopped after `--timeout` (default
  `1h`), the whole process tree, and recorded as `timeout` with
  exit code 124.
- **Consent is never bypassed or surprised.** Adding a compiled
  app that declares `[permissions]` asks the same consent question
  as its first run (or takes `--yes`); the decision is remembered
  for that exact app and permission set. If the app later changes,
  the scheduled run fails — recorded in the history and notified
  if configured — instead of prompting at 3 a.m. Declared secrets
  come from the vault (`ow secret set`) as usual; `add` warns
  about declared secrets that are not set yet.

## Notifications

`.ow` apps can notify directly:

```ow
let shown = notify("Backup done", "3 files copied")
```

`notify(title, body)` returns `true` if the notification was
shown. It uses `notify-send` on Linux, `osascript` on macOS, a
PowerShell toast on Windows and `termux-notification` on Android
(Termux). Title and body are always passed as separate arguments
or environment values, never interpolated into a shell command. A
failed notification is `false`, never an app error. When the app
declares `[permissions]`, it also needs `notify = true` there.
`OW_NOTIFY=off` disables notifications; `OW_NOTIFY_LOG=<file>`
appends them to a file instead of showing them (for tests and
headless automation).

Scheduled runs can notify automatically with
`--notify never|always|success|failure` (default `failure`). If
no notification backend works, the message lands in
`~/.openwork/logs/notifications.log` and the daemon log instead of
vanishing.

## Run history and logs

Every manual and scheduled `ow run` is recorded under
`~/.openwork/runs/`: one JSON file per run (app, path, SHA-256
hash of the app file, trigger `manual`/`scheduled`/
`manual-schedule`, start time, duration, exit code, status) plus
the captured stdout and stderr. Each stream keeps at most
256 KiB; the terminal output itself is never truncated. Known
secret values (the app's declared vault secrets) are redacted
from the stored output, and the home folder is shown as `~`.
Watch sessions, `ow test`, `ow repl`, `--list`, `--dry-run` and
apps read from standard input are not recorded.

```sh
ow history [app] [--limit N] [--json] [--prune]
ow logs <run-id> [--stdout|--stderr]
```

Recording is on by default; turn it off with `history = off` in
config (`ow config set history off`) or `OW_NO_HISTORY=1`.
Retention defaults to 90 days and the newest 500 runs
(`history_days`, `history_max` in config), pruned as new runs are
recorded. History files are mode 0600 where the system supports
it. What an app prints is what is stored (minus redacted
secrets): if an app prints sensitive data, it is in its log.

## Run reports and dry runs

```sh
ow run --report app.ow
ow run --report-file report.json app.ow
ow run --dry-run app.ow
```

`--report` writes a JSON report under `~/.openwork/reports/`
(or the `--report-file` path): app, hash, language, trigger,
start, duration, exit code, status, embedded bundle size,
declared dependencies and declared permissions. The path is
printed on standard error.

`--dry-run` executes nothing. It validates the app (`ow check`,
including imports and the embedded bundle digest), shows the
declared permissions and whether consent is already granted,
still needed, or previously denied, whether each declared secret
is set, and what would happen with dependencies (`--offline` and
`--no-deps` are reported as they would apply). The exit code is
0 when the app is ready and 1 when there are problems. It
combines with `--report`.

## Crash reporting (opt-in, off by default)

```sh
ow config crash-reporting on
ow config crash-reporting status
ow config crash-reporting off
```

Nothing is collected or sent unless you turn this on, and there
is no OpenWork server: a crash report is a local JSON file under
`~/.openwork/crashes/`, written when a recorded run exits
non-zero. It contains exactly: the `ow` version, the operating
system and architecture, the app name and its SHA-256 hash, the
language, the trigger, the start time, the duration, the exit
code, and the last part of the error output with known secret
values redacted and the home folder shown as `~`. It contains
no source code, no secret values, no environment variables and
no full paths.

Sending happens only if you also configure your own endpoint:

```sh
ow config set crash_endpoint https://example.com/openwork-crashes
```

Then each report is also POSTed there as JSON with `curl`
(10 second timeout). A failed send keeps the local copy and
never changes the app's exit code. `OW_CRASH_REPORTING=1` and
`OW_CRASH_ENDPOINT` override the config for one run or in CI.

## Configuration summary

In `~/.openwork/config.toml` (`ow config show|set`):

| Key | Default | Meaning |
| --- | --- | --- |
| `history` | `on` | Record runs under `~/.openwork/runs` |
| `history_days` | `90` | Drop recorded runs older than this |
| `history_max` | `500` | Keep at most this many recorded runs |
| `crash_reporting` | `off` | Write local crash reports on failed runs |
| `crash_endpoint` | empty | Your own server to POST crash reports to |

Environment overrides: `OW_NO_HISTORY`, `OW_HISTORY`,
`OW_CRASH_REPORTING`, `OW_CRASH_ENDPOINT`, `OW_NOTIFY`,
`OW_NOTIFY_LOG`, `OW_TZ_OFFSET_MINUTES`, `OW_RUN_TIMEOUT_SECS`
(timeout for a manual run), `OW_HOME`.
