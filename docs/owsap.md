# OWSAP: quarantined worker isolation

OWSAP is the OpenWork app isolation layer. `ow run --quarantine` runs
every app in a **separate worker process** supervised by `ow`, at one
of two honestly declared levels:

- **`strong`** (Linux): the worker runs inside
  [bubblewrap](https://github.com/containers/bubblewrap) (`bwrap`)
  with kernel namespaces, plus a seccomp denylist on
  `x86_64`/`aarch64`. On macOS the worker runs under
  `sandbox-exec` with a deny-default SBPL profile. Either way it is
  claimed only after a live probe with the exact production setup
  passes on this machine.
- **`brokered`**: process separation with a capability broker —
  private working directory, environment allowlist, quotas and an
  audit trail (on Windows, a kill-on-close job object as well).
  This is **not** a kernel sandbox, and OpenWork says so wherever
  the level is shown.

```sh
ow run --quarantine app.ow
ow run --quarantine --sandbox strong app.ow      # fail instead of falling back
ow run --quarantine --sandbox brokered app.ow    # never attempt strong
ow run --quarantine --timeout 30 --restart 2 app.ow -- --name Ada
ow run --quarantine --max-output 64K --max-memory 128M app.ow
ow sandbox [--json] [--policy <file>] [app.ow]   # what is enforced here?
ow ps [--prune]
ow inspect <instance-id> [--json]
ow logs <instance-id>
ow kill <instance-id>
```

## Strong sandbox (Linux, bubblewrap)

When `bwrap` is found (`/usr/bin/bwrap`, then `PATH`; `OW_BWRAP`
overrides the location and an empty `OW_BWRAP` disables strong), the
supervisor first **probes** it: this same `ow` binary is run inside
`bwrap` with the production flags and must prove from the inside that
a file outside the sandbox is unreadable, `/etc/passwd` is absent,
the app bind is read-only and the data bind is writable. Only a
passing probe is reported as enforced `strong` — by `ow run
--quarantine`, by `ow ps`/`ow inspect`, and by `ow sandbox`
(`"wired": true, "probe_ok": true`, plus a human-readable `reason`).
If `bwrap` is missing or the probe fails, quarantine falls back to
`brokered` and prints the reason on stderr and in the audit log
(`sandbox-fallback` event); `--sandbox strong` refuses to run the app
at all instead. A strong spawn failure after a passing probe also
falls back once, loudly.

The worker command is, in essence:

```sh
bwrap --unshare-all --die-with-parent --new-session --cap-drop ALL \
  --seccomp 3 --hostname openwork-sandbox \
  --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib \
  --symlink usr/lib64 /lib64 --symlink usr/sbin /sbin \
  --dev /dev --tmpfs /tmp --dir /ow \
  --bind <instance>/data /ow/data --bind <instance>/cwd /ow/cwd \
  --ro-bind <app.ow> /ow/app.ow --ro-bind <ow> /ow/ow \
  --ro-bind <instance>/ipc.hello /ow/ipc.hello \
  --chdir /ow/cwd --clearenv --setenv ... -- /ow/ow __owsap-worker /ow/app.ow
```

- `--unshare-all` unshares user (try), IPC, PID, network, UTS and
  cgroup (try) namespaces: no network access (only a loopback
  interface with no address), no host processes, no shared IPC.
- Minimal system: `/usr` read-only plus merged-usr symlinks, a
  minimal `/dev`, a tmpfs `/tmp`. **No home directory, no `/etc`, no
  `/proc`** (a host `/proc` bind would leak host PIDs). System tools
  under `/usr/bin` exist but are confined the same way.
- The only writable binds are the instance `data/` (`/ow/data`, also
  `HOME`, `OW_HOME` and `OWSAP_DATA_DIR`) and `cwd/` (`/ow/cwd`).
  The app file, the `ow` binary and the IPC handshake are single
  read-only file binds. The app's own directory is not visible, so
  strong quarantine is single-file: sibling modules/assets and the
  per-app data folder under the real `~/.openwork` are not available
  inside (state lives in the instance folders, which persist in the
  registry until `ow ps --prune`).
- Environment is rebuilt from scratch: fixed `PATH`,
  `LANG`/`LC_ALL`/`TERM` inherited, `HOME=/ow/data`,
  `OWSAP_SANDBOX=strong`. The trust/consent store starts empty inside
  the data bind, so permission-gated features behave as on a fresh
  machine.
- `--die-with-parent` plus the PID namespace mean killing the
  supervisor or the `bwrap` process collapses the whole worker tree.

An escape test in the suite runs a legacy unrestricted app that tries
to `read()` a secret file outside its instance folders: in strong
mode the read fails at the kernel level and the secret never reaches
stdout.

### Seccomp denylist (Linux, x86_64/aarch64)

The filter is classic BPF generated in pure Rust (no libseccomp, no
`unsafe`): written to a file in the instance folder and reopened as
fd 3 by a fixed `/bin/sh` wrapper for `bwrap --seccomp 3`, which
closes it before exec. It blocks the escape-shaped syscall surface
the namespaces leave reachable — `unshare`/`setns`, mount family,
module loading, `bpf`, `ptrace`/`process_vm_*`, keyring, `kexec`,
`reboot`, clock/hostname setting and friends — with `EPERM`, and
feature-probe syscalls (`clone3`, `io_uring_*`, `openat2`) with
`ENOSYS` so library fallbacks engage. A foreign-architecture binary
(e.g. 32-bit on x86_64) is killed by the arch check instead of
bypassing the number table, and x32-style numbers are refused.

It is a **denylist, not an allowlist**: ordinary syscalls stay
allowed, so confined system tools keep working. The probe verifies
it from inside by trying to create a user namespace (`unshare -U`)
when that tool exists in the minimal system bind; success there
fails the probe. On other architectures there is no verified syscall
table, no filter is loaded, and the probe/report say seccomp is not
enforced instead of guessing numbers.

### macOS (sandbox-exec)

On macOS, strong runs the worker under `sandbox-exec -p <profile>`
with a generated deny-default SBPL profile: read-only system paths
(`/usr`, `/bin`, `/sbin`, `/System/Library`, dyld cache), the app,
the `ow` binary and the handshake as single readable files, only the
instance `data/`/`cwd/` writable, `HOME`/`TMPDIR` inside `data/`,
and no network allowance at all. `OW_SANDBOX_EXEC` overrides the
tool location; an empty value disables strong. The same live probe
gates the claim, so a profile a given macOS release rejects falls
back to `brokered` with the reason. Honest limit: this wiring was
written and unit-tested (profile/argv) on Linux, compile-checked
for `aarch64-apple-darwin`, and has **not** been exercised on macOS
hardware yet.

### Landlock: detected, not enforced

`ow sandbox` reports the kernel version, whether `landlock` is in
the active LSM list and whether the kernel is new enough (>= 5.13),
and declares `"landlock_enforced": false`. It is deliberately not
enforced yet: applying a ruleset in the brokered worker needs raw
syscalls (this crate denies `unsafe` outside the translator FFI,
and even the read-only ABI probe would need one) plus a policy for
the trust store, sibling modules and home-installed runtimes that
brokered mode legitimately touches. Detection without enforcement
is stated, never upgraded.

### Honest limits of strong

- Windows/Android stay `brokered` (Windows gets a job object, see
  below); `firejail` is detected by `ow sandbox` but not wired, and
  never upgrades the reported level.
- Seccomp is a denylist (above), not an allowlist, and only on
  x86_64/aarch64. No Landlock policy yet (above). The worker can
  still run confined system tools from `/usr/bin`.
- `--unshare-all` uses user/cgroup namespaces in "try" mode: on a
  kernel without unprivileged user namespaces the mount/network/PID
  isolation still applies, but UID mapping may not. Running `ow` as
  root is not recommended; the sandbox is designed for a normal user.
- No `/proc` and no `/etc` inside: apps or tools that need them
  (DNS, NSS lookups, `/proc/self/...`) will fail inside strong
  quarantine. Network is denied by namespace, not by a proxy, so
  declared `net` permissions cannot be honoured in strong mode yet.
- Resource quotas are the supervisor limits below, not cgroups.

## Brokered worker

The fallback (and the only level on Windows/Android) still gives
the worker:

- A **private working directory** per instance
  (`~/.openwork/instances/<id>/cwd`) and a separate data folder
  (`.../data`, exposed as `OWSAP_DATA_DIR`). Brokered paths are
  validated against traversal, absolute paths and symlink escapes.
- An **environment allowlist**: only `PATH`, `LANG`, `LC_ALL`, `TERM`,
  `OW_HOME` and `HOME` are inherited, plus `OWSAP_INSTANCE`,
  `OWSAP_DATA_DIR`, `OWSAP_IPC_HELLO` and `OWSAP_SANDBOX=brokered`.
  Secrets in your shell environment do not leak into the app.
- The same limits, registry and audit as strong mode.

`brokered` is not an OS sandbox: a malicious app can still read files
the user can read, subject to the permission manifest checks in
[trust.md](trust.md).

On Windows the brokered worker is also assigned to a **job object**
(`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, plus the `--max-memory` quota
as process/job memory limits when set), via hand-declared kernel32
FFI with no extra dependencies. That guarantees the whole worker
tree dies when the supervisor's job handle closes — including when
the supervisor itself is killed — but it is cleanup/limits only,
not a filesystem or network sandbox, so the level stays `brokered`.
Known limits: assignment happens right after spawn (std cannot hand
over a suspended child's thread handle), so a grandchild spawned in
the first instants could escape the job and `taskkill /T` remains
the backstop; a job-assignment failure is warned about and audited
(`job-object-failed`), never silently claimed. This code is
`cfg(windows)`-gated with its limit logic unit-tested on every
platform and compile-checked for `x86_64-pc-windows-gnu` in
isolation, but not yet run on Windows hardware.

## Limits, restart and quotas

All limits stop the whole worker tree, mark the instance
`killed-limit`, write an audit `limit` event and make `ow` exit 124:

- **Wall clock**: `--timeout <secs>` (default 300), per attempt.
- **Output quota**: `--max-output <size>` (default `1M`; sizes accept
  `K`/`M`/`G` suffixes). Stdout and stderr share one budget; output
  beyond it is drained and dropped, and the worker is stopped.
- **Memory quota**: `--max-memory <size>` (minimum `16M`; Unix and
  Windows, refused elsewhere rather than faked). On Windows it is
  the job object's process/job memory limit. On Unix enforcement is
  two-layer: the supervisor polls the worker tree's resident memory
  on Linux (`/proc/<pid>/status` `VmRSS`, children included) and
  stops it over quota, and the child sets `RLIMIT_DATA` via the
  shell `ulimit` builtin before exec as a hard backstop (floored at
  64 MiB, because the embedded translator runtime needs that much
  room to start; `RLIMIT_AS` is not used for the same reason — it
  reserves ~512 MiB of address space). A fast allocator can abort
  against the backstop between polls; that is classified as
  `killed-limit` too. Polling means a brief spike can overshoot the
  quota before the next check.
- **Restart with backoff**: `--restart <n>` (max 10) reruns a failed
  attempt (nonzero exit or limit kill) in the same instance folders,
  so `cwd`/`data` state carries over, after an exponential backoff
  (250 ms, 500 ms, 1 s, …, capped at 5 s;
  `OW_RESTART_BACKOFF_MS` overrides the base for tests/CI). Each
  restart is printed and audited (`restart` event); `ow inspect`
  shows the attempt count. The final exit code is the last attempt's
  (124 when the last attempt was limit-killed).

## Registry, orphan recovery and audit

- **Instance registry** (`~/.openwork/instances/<id>.json`): id, app
  path and fingerprint, PID, state
  (`starting|running|suspended|stopping|crashed|killed-limit|exited`),
  start time, exit code, sandbox level, attempt count and a `detail`
  explaining the level/state (probe result, fallback reason, orphan
  note). `ow ps` lists instances, `ow inspect` shows one, `ow kill`
  stops a running worker tree.
- **Orphan recovery**: before `ps`/`inspect`/`kill` and before a new
  quarantine run, active instances whose worker PID is gone — or was
  reused by an unrelated process (checked via `/proc/<pid>/cmdline`
  on Linux), or that never started a worker — are marked `crashed`
  with an `orphan-recovered` audit event instead of haunting `ow ps`
  as phantom "running" entries. `ow ps --prune` additionally removes
  terminal instances and their folders.
- **Audit log** (`~/.openwork/audit.jsonl`, rotated at 1 MiB):
  `start`, `sandbox-fallback`, `restart`, `limit`, `kill`,
  `killed-limit`, `exit`, `orphan-recovered` and `prune` events.
  Secret-looking values (`token=...`, `password=...`) are redacted
  before anything is written.

## Supervisor and IPC

The supervisor never executes app code. It spawns the worker through a
hidden entry point and hands it a typed, versioned IPC handshake frame
(`OWSAP/1 hello <len>`), authenticated per instance id (bound
read-only into the strong sandbox); the worker verifies the frame
before running anything. IPC messages are capped at 64 KiB and the
parser is fuzz-tested: malformed frames are errors, never crashes.

A crash or kill of the worker does not take the supervisor, the
Launcher or other apps down with it. Ten quarantined apps at once stay
distinguishable in `ow ps` and terminable one by one.
