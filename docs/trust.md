# Trust: permissions, consent, secrets and secret scanning

An OpenWork app can declare what it needs, ask the user once, and keep
its secrets out of the distributed file. This page describes the
model, including what it does **not** protect against.

## Declaring permissions

Permissions live in `openwork.toml` in the project folder:

```toml
[permissions]
read = ["data/**", "assets/**"]
write = ["out/**"]
env = ["HOME", "LANG"]
net = ["api.example.com"]
secrets = ["API_KEY"]
run = false
notify = true
```

| Key | Meaning |
| --- | --- |
| `read` | Path patterns the app may read: `data/**`, `notes.txt`, `out/*.log`, `*`. Relative patterns resolve against the working directory. Assets are checked as `assets/<name>`, so declare `assets/**` to read shipped data. |
| `write` | Path patterns the app may write or append to. |
| `env` | Environment variable names the app may read (`*` for all). |
| `net` | Hosts the `.ow` HTTP built-ins (`http_get`/`http_post`/`http_request`) may contact: exact host, `*` for any, `*.example.com` for subdomains only (the apex needs its own entry), optionally pinned to a port (`api.example.com:8443`). Enforced, redirects included; see [http.md](http.md). |
| `secrets` | Secret names the app may read from the vault (`*` for all stored for the app). |
| `run` | `false` (default), `true`, or a list of external command names the app declares. `open()` in `.ow` needs `true` or `"open"` in the list. |

Anything not declared is denied for the accesses `ow` controls.
Declaring an empty `[permissions]` section means deny everything
controlled.

`ow compile` records the manifest in the wrapper as
`let permissions = "{...}"`, covered by the certificate like every
other wrapper line, and `ow info` (text and `--json`) shows it.

An app with **no** `[permissions]` section is a legacy app: it runs
unrestricted, exactly as before this feature. `ow info` says
`permissions: none declared (legacy unrestricted app)` so the
difference is visible instead of silent.

## Consent

The first run of a compiled app that declares permissions shows the
full list (including the categories denied) and asks:

```text
ow: `demo` asks for these permissions:
  read files:    data/**
  write files:   none
  environment:   HOME
  network hosts: api.example.com
  secrets:       API_KEY
  run commands:  none
Allow `demo` to run with these permissions? [y/N]
```

The decision is remembered in `~/.openwork/trust.tsv` for that exact
wrapper content plus permission set. Editing the app or widening its
permissions asks again; a denied app stays denied until
`ow trust forget <app>`. `ow trust list` shows remembered decisions.

- `ow run --yes` allows and remembers; `OW_TRUST_YES=1` does the
  same for CI.
- `ow run --deny` refuses for that run without recording.
- Without a terminal and without a remembered decision, the run is
  refused with instructions instead of guessing.

A plain `.ow` source with `openwork.toml` next to it is the
developer's own app: permissions are enforced and secrets injected,
but no consent prompt appears. `ow test` and `ow repl` do not apply
a manifest; they are development tools running your own code.

## Trusted publishers

Permission consent (above) is per app. Publisher consent is separate
and per signing key: `ow verify` reports a signed app as **trusted**
only when its publisher fingerprint was recorded explicitly with
`ow trust publisher <fingerprint>` (persisted in
`~/.openwork/trusted-publishers.tsv`); an intact signature by an
unknown key is reported as **untrusted**, and a revoked key
(`~/.openwork/revoked.tsv`) fails verification even if it was
trusted. Key rotation (`ow keygen --rotate`) archives the old key and
never trusts the new one automatically. See [identity.md](identity.md).

## What is enforced, honestly

Enforced by `ow`:

- `.ow` built-ins check the manifest before acting: `read`,
  `write`, `append_text`, `env`, `open`, `asset_text`,
  `asset_bytes`, `assets()` and `secret` are denied unless declared.
  Path patterns are matched after canonicalizing as much of the
  target as exists, so a symlink inside an allowed folder does not
  smuggle the app outside it.
- The HTTP built-ins check `net` before connecting, and again for
  every redirect target, so an allowed host cannot bounce the app
  to an undeclared one. Entries are an exact host (any port), `*`
  (any host), `*.example.com` (subdomains only — `example.com`
  itself needs its own entry), or any of those pinned to a port
  (`api.example.com:8443`, `*.example.com:8443`). An
  `Authorization` header is dropped when a redirect crosses to a
  different host or port. See [http.md](http.md).
- For other languages, the child process only inherits the declared
  `env` variables, the declared secrets, and a small essential set
  (`PATH`, `HOME`, `LANG`, `TERM`, temp folders, display variables,
  and the Windows system variables). Everything else is removed from
  the environment before the app starts.

**Not** enforced, because there is no OS sandbox:

- A Python, JavaScript or other non-`.ow` app that was granted
  consent runs with your user's rights. It can read files and use
  the network regardless of `read`/`net` declarations. The consent
  prompt warns about this in plain words. Treat consent for such an
  app as "I trust this code", not as a sandbox.
- `run` is still a declaration shown at consent time (apart from
  `open()`, which checks it): the `.ow` language has no subprocess
  built-in yet, so there is nothing else to gate today; when one
  arrives it will check this list. `net`, by contrast, is enforced
  now for the `.ow` HTTP built-ins — but only there: it does not
  stop a non-`.ow` app, or anything else running as your user, from
  using the network.
- `home()`, `cwd()`, `os()` and `sep()` disclose basic facts about
  the machine and are not gated.

## Secrets

Declare names, never values:

```toml
[permissions]
secrets = ["API_KEY"]
```

```text
print secret("API_KEY")
```

In other languages the value arrives as an environment variable of
the same name. Set and manage values per app:

```sh
ow secret set demo API_KEY     # hidden prompt, or pipe the value
ow secret list demo            # names only, never values
ow secret remove demo API_KEY
```

The value is read from a hidden terminal prompt or from stdin,
never from the command line, where the process list would show it.
Secret values are never embedded in a wrapper, written to a log, or
printed by `ow scan`/`ow info`. If a declared secret is not set,
`ow run` warns with the exact `ow secret set` command, and
`secret("NAME")` fails clearly if the app actually reads it.

### Where values are stored

- **OS keychain when available**: `secret-tool` (libsecret) on
  Linux, `security` (Keychain) on macOS, DPAPI `CurrentUser` through
  PowerShell on Windows (only the protected blob is stored).
- **File fallback**: `~/.openwork/secrets/<app>.vault`, mode `0600`
  in a `0700` folder. This is **not encrypted**; file permissions
  are the only protection, and `ow secret set` warns when it is
  used. Base64 in the file is only an encoding so any value fits one
  line.

`OW_SECRET_BACKEND=auto|keychain|file` forces a backend (tests use
`file`). `OW_HOME` moves the whole `~/.openwork` trust folder.

Threat model: the vault protects secrets from being committed,
embedded in a distributed app, or read by other local users (with
the keychain, also from casual file disclosure). It does not protect
against malware running as your user, which can ask the keychain or
read the fallback file the same way `ow` does. No home-grown
cryptography is used anywhere in this feature.

## Secret scanning

```sh
ow scan            # current folder
ow scan demo --json
```

`ow scan` looks for likely secrets with hand-written matchers (no
regex dependency): AWS access keys, GitHub tokens, `sk-` API keys,
Slack and Google tokens, JWTs, private key blocks, passwords inside
URLs, and hard-coded `password = "..."`-style assignments with
non-placeholder values. Findings print file, line and rule with the
value always redacted, and the exit code is 1 when anything is
found, so CI can gate on it.

- A `.env` file is reported by key name only. It is already excluded
  from embedding; declare the names under `[permissions] secrets`
  and store values with `ow secret set` instead.
- A compiled wrapper is scanned through its embedded sources, so a
  secret baked into a single-file app is found again.
- Mark a false positive with `ow:allow-secret` on the line, or list
  paths (exact, folder prefix, or `*.ext`) in `.owignore-secrets`.
- Build output, dependency folders and `.git` are skipped.

`ow compile` scans the project automatically and warns with redacted
findings; `--strict-secrets` refuses to compile until they are gone.
A secret embedded in a single-file app ships to every recipient, so
the warning is worth reading.

Scanning is a safety net, not a proof: it finds known token shapes
and obvious assignments, and it can miss a secret that looks like
ordinary text. Keep real values in the vault from the start.
