<p align="center">
  <img src="launcher/src-tauri/icons/128x128.png" width="96" alt="OpenWork icon">
</p>

<h1 align="center">OpenWork</h1>

<p align="center"><strong>Your script. One file. Runs anywhere.</strong><br>
Turn a small app into a single <code>.ow</code> file that runs on Windows, macOS, Linux and Android — no installer, no runtime setup for your users.</p>

<p align="center">
  <a href="https://github.com/ciao22king/OpenWork/releases/latest"><img alt="Get it on GitHub Releases" src="https://img.shields.io/badge/Get_it_on-GitHub_Releases-181717?style=for-the-badge&logo=github&logoColor=white"></a>
  <a href="https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext"><img alt="Get it on the VS Code Marketplace" src="https://img.shields.io/badge/Get_it_on-VS_Code_Marketplace-007ACC?style=for-the-badge&logo=visualstudiocode&logoColor=white"></a>
  <a href="https://www.reddit.com/r/OpenWorkRunner/"><img alt="Join r/OpenWorkRunner" src="https://img.shields.io/badge/Join-r%2FOpenWorkRunner-FF4500?style=for-the-badge&logo=reddit&logoColor=white"></a>
  <a href="https://www.instagram.com/openwork.runner/"><img alt="Follow on Instagram" src="https://img.shields.io/badge/Follow-Instagram-E4405F?style=for-the-badge&logo=instagram&logoColor=white"></a>
</p>

<p align="center">
  <img alt="F-Droid coming soon" src="https://img.shields.io/badge/F--Droid-coming_soon-1976D2?style=for-the-badge&logo=fdroid&logoColor=white">
  <img alt="Snap Store coming soon" src="https://img.shields.io/badge/Snap_Store-coming_soon-E95420?style=for-the-badge&logo=snapcraft&logoColor=white">
  <img alt="Flathub coming soon" src="https://img.shields.io/badge/Flathub-coming_soon-4A86CF?style=for-the-badge&logo=flathub&logoColor=white">
  <img alt="AUR coming soon" src="https://img.shields.io/badge/AUR_%2F_paru-coming_soon-1793D1?style=for-the-badge&logo=archlinux&logoColor=white">
</p>

<p align="center">
  <a href="https://github.com/ciao22king/OpenWork/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ciao22king/OpenWork?label=release"></a>
  <a href="https://github.com/ciao22king/OpenWork/actions"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ciao22king/OpenWork/ci.yml?label=CI"></a>
  <a href="https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext"><img alt="Marketplace installs" src="https://img.shields.io/visual-studio-marketplace/i/openwork.openwork-ext?label=extension%20installs"></a>
  <a href="LICENSE"><img alt="License Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <a href="https://github.com/ciao22king/OpenWork/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/ciao22king/OpenWork?style=social"></a>
</p>

<p align="center">
  <img src="docs/screenshots/launcher-home.png" width="720" alt="OpenWork Launcher home screen">
</p>

## Why OpenWork?

- **One file, everywhere** — a single UTF-8 `.ow` source runs on Windows, macOS, Linux and Android with the `ow` runner or the Launcher GUI.
- **19 languages, one wrapper** — wrap existing Python, JavaScript, Go, Rust and more projects into a single shareable file.
- **Batteries included** — stdlib (JSON, CSV, HTTP, SQLite/KV), modules/imports, test runner, REPL, watch mode and a web playground.
- **Trust built in** — permission manifest, per-hash consent, secret vault and `ow scan` before anything runs.
- **Real tooling** — VS Code extension + `ow lsp` language server: diagnostics, completion, go-to-definition, formatting.
- **Self-updating** — Launcher and apps update themselves from GitHub releases, with rollback if a check fails.

## Quick start

Download the Launcher or the `ow` CLI for your system from the
[latest release](https://github.com/ciao22king/OpenWork/releases/latest),
then:

```text
ow new hello.ow       # create a single-file app
ow run hello.ow       # run it
ow check hello.ow     # validate it before sharing
```

See [docs/install.md](docs/install.md) for install instructions per platform.

> ⭐ If OpenWork saves you a setup headache, a star helps other people find it.

## Workspace layout

- [`framework/`](framework): the `.ow` lexer, parser, validator, and runtime.
  The runtime gets its numeric logic from the C core.
- [`runner/`](runner): the `ow` command-line application. It owns process
  handling and links the Go translator into the `ow` binary.
- [`c/`](c): the logic core, written in C and linked into the framework.
  It does arithmetic, remainder, negation, comparison, power, clamp, and
  square root.
- [`go/`](go): the translator. It scans a project with goroutines and builds
  the `.ow` wrapper.
- [`examples/`](examples): runnable `.ow` programs.
- [`editors/vscode/`](editors/vscode): the VS Code extension for `.ow`
  files.
- [`playground/`](playground): the web playground — the framework
  compiled to WebAssembly behind a static page.

## Build and test

Install Rust 1.75 or newer and Go 1.21 or newer. The framework compiles the C
logic core with your system C compiler, so keep `cc` (GCC, Clang, or MSVC)
available.

```sh
cargo test
cargo build --release
```

The runner is `target/release/ow` (Windows: `target/release/ow.exe`). To
cross-compile, install the desired Rust target and its platform linker, then
build the runner package for that target with Cargo.

`sh scripts/test-cli.sh target/debug/ow` tests every command end to end. The
CI workflow runs it on Linux, macOS, and Windows.

Go is needed only for the build. `runner/build.rs` builds the translator and
links it into the `ow` binary, so `ow compile` works with no extra file.

## Editor support

[![Get it on the VS Code Marketplace](https://img.shields.io/badge/Get%20it%20on-VS%20Code%20Marketplace-007ACC?logo=visualstudiocode&logoColor=white)](https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext)
[![Marketplace version](https://img.shields.io/visual-studio-marketplace/v/openwork.openwork-ext?label=OpenWork%20Runner)](https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext)
[![Marketplace installs](https://img.shields.io/visual-studio-marketplace/i/openwork.openwork-ext)](https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext)

Get the **OpenWork Runner** extension on the
[VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=openwork.openwork-ext)
(`openwork.openwork-ext`), or install it from the command line:

```sh
code --install-extension openwork.openwork-ext
```

The VS Code extension in [`editors/vscode/`](editors/vscode) adds syntax
highlighting, snippets, hover and completion for every built-in,
diagnostics, go-to-definition, document symbols and formatting from the
`ow lsp` language server (with a built-in fallback when `ow` is missing
or old), run / watch / test / REPL commands, and an OpenWork sidebar
with quick actions, the workspace examples, and compile / verify / info
for the current project. Any other editor can use `ow lsp` directly; see
[`docs/lsp.md`](docs/lsp.md). It needs the `ow` command on the `PATH`
(or the `openwork.owPath` setting) for diagnostics and commands;
highlighting works without it. See
[`editors/vscode/README.md`](editors/vscode/README.md) for settings and
development instructions.

## Automatic updates

OpenWork Launcher has an **Updates** card in **Settings** (bilingual English
and Italian). It checks the latest stable release of
`ciao22king/OpenWork`, compares the installed app and `ow` CLI versions, and
shows if a new version is available. The **Update automatically** switch is
on by default: the Launcher checks at startup in the background and installs
a new release on its own. The update installs the right file for the system
and the package format: `.deb` with `dpkg` on Linux Mint and Ubuntu,
in-place replacement for an AppImage, the setup `.exe` on Windows, the `.dmg`
copied to Applications on macOS, and the signed universal APK with the
Android installer on Android. It also updates the `ow` CLI and the
framework, which is bundled with `ow`. Without a network or without
permission, the card shows the error and the manual step. See
[docs/updates.md](docs/updates.md).

Apps update too: an author declares `version` and an `[update]`
source (a JSON manifest URL, or a GitHub repository whose latest
release carries the new single file) in `openwork.toml`, and
`ow update <app>|--all [--check]` downloads the new version,
verifies its SHA-256 (and publisher certificate when provided),
checks it, asks fresh consent when permissions changed, and only
then replaces the app — keeping the previous version for
`ow rollback <app>` and restoring it automatically when the
post-update check fails. Data and secrets are never touched, and
nothing updates itself unless `app_updates = auto` opts the daemon
in. Release packaging for winget, Scoop, Homebrew, Flatpak and
F-Droid is generated from the published release by
`scripts/release-channels.py` (dry-run diff by default), and
`scripts/sign-release.sh` / `scripts/verify-release.sh` handle
Authenticode, macOS notarization and signed `SHA256SUMS` when the
maintainer's certificates are configured. See
[docs/updates.md](docs/updates.md) and
[docs/release.md](docs/release.md).

## Missing tools and packages

When a language tool is missing, `ow run`, `ow compile`, `ow check`,
`ow doctor`, `ow languages`, `ow info` and the Launcher Settings list show the
exact package for the running system instead of a generic install message.
OpenWork detects Linux Mint, Ubuntu, Debian, Fedora, Arch, Alpine, Termux,
macOS and Windows at runtime. For example, on Linux Mint a missing Python
prints `sudo apt install python3`, PHP prints `sudo apt install php-cli` and a
missing C compiler prints `sudo apt install build-essential`. On Fedora the
same tools use `sudo dnf install ...`, on Arch `sudo pacman -S ...`, on
Alpine `sudo apk add ...`, on Termux `pkg install ...`, on macOS
`brew install ...` and on Windows `winget install --id ... -e` (or `choco
install ... -y`).

## CI

Every push and every pull request runs `.github/workflows/ci.yml`. The job
named `CI` depends on all the others, so its state is the state of the run: a
green `CI` means that every job passed, and a red `CI` lists the jobs that
failed.

- `Rust format`, `Rust lints, docs and unsafe`: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo doc` with warnings as errors, and a check that `unsafe` stays in the
  two FFI modules. The library denies `unwrap`, `expect` and `panic!`.
- `Minimum Rust version`: builds and tests with the `rust-version` declared in
  `Cargo.toml`, and checks that this file names the same version.
- `Test (Linux, Windows)`: `cargo test --workspace --all-features` plus
  the command-line and certificate tests. On Linux a warning fails the build
  and every language tool must be present.
- `macOS tests and builds`: one job on `macos-latest` runs the workspace tests,
  the Python, Rust, Go and Swift projects, the Swift integration tests, the
  end-to-end test, the release binary, and `setup.sh`. One job keeps GitHub from
  cancelling extra macOS jobs that wait in the queue.
- `Rust GUI showcase`: builds, lints and tests `packages/rust-gui`, opens its
  window under Xvfb, saves and checks a PNG screenshot, uploads it as an
  artifact, and checks the headless message and window startup of
  `ow new --lang rust --kind gui`.
- `Test order and repetition`: runs the tests one at a time, then repeats the
  build-lock and cache tests five times.
- `Coverage`: `cargo llvm-cov` and `go test -coverprofile` must stay above the
  floor written in the workflow; the reports are artifacts of the run. A
  change that drops the coverage below the floor fails the job.
- `Go translator`: `gofmt`, `go vet`, `go build`, `go test -race`,
  `govulncheck`, and `staticcheck` as a report.
- `C logic core`: builds `c/logic.c` with gcc and clang under `-Wall -Wextra
  -Werror -pedantic`, then runs its tests with the address and
  undefined-behavior sanitizers.
- `Language <name>`: one job for each of the nineteen languages. Each job
  installs its tool, then runs `ow new`, `ow compile`, `ow run` with arguments,
  an app that exits with 7, a broken `.ow` file and a missing tool. Dart and
  Kotlin run in `Language SDK` because their downloads are large; Swift runs in
  `Language Swift (Linux)` and in the `macOS tests and builds` job.
- `End to end`: a folder name with spaces, brackets and non-ASCII text, a
  compile, a run, a move of the whole folder, a run from the cache, a recompile,
  a deleted project and an exit code.
- `Cache and parallel runs`: four `ow run` calls at the same time on one
  project, two projects at the same time, and cache invalidation after an edit.
- `Documents`: compiles and runs every `ow` block in `README.md`, `docs/*.md`
  and `CHANGELOG.md`, runs the README commands, compares the output promised in
  `docs/examples.md`, checks that every language has a README row and a CI job,
  and runs `markdownlint-cli2` as a blocking check. A word list catches Italian
  text in the tracked files.
- `Workflows and scripts`: `actionlint`, `yamllint`, `shellcheck -S warning`,
  tests for `setup.sh` and `scripts/termux-install.sh`, `scripts/check-repo-text.sh`,
  a parse of every `.ps1`, and a check that no action follows a moving branch.
- `Security and dependencies`: `cargo deny check` (licenses, advisories,
  duplicates, sources), `cargo audit`, and `gitleaks`.
- `Release build`: `cargo build --release` on Linux and Windows, a run of the
  binary, a check of its shared libraries, and the binary as an artifact. The
  macOS release build runs in `macOS tests and builds`. No tag and no release
  are created.
- `Setup script`: runs `setup.sh` on Linux and `setup.ps1` on Windows and calls
  the installed `ow`; macOS runs `setup.sh` in `macOS tests and builds`.

Only `staticcheck` reports without blocking; `markdownlint` fails the job when
a document has an error. A missing tool is not silent: on Linux and macOS
`OW_REQUIRE_TOOLS` turns a skipped language test into a failure.

## Install

`setup.sh` (Linux, macOS) and `setup.ps1` (Windows) download the prebuilt
`ow` binary for the current system from the latest GitHub Release, run a
smoke test and install `ow` for the current user. When the download is not
available they check Rust, Go and a C compiler, build the release runner,
run the same smoke test and install `ow`.

```sh
./setup.sh
curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/setup.sh | sh
```

```powershell
powershell -ExecutionPolicy Bypass -File .\setup.ps1
irm https://raw.githubusercontent.com/ciao22king/OpenWork/main/setup.ps1 | iex
```

By default `ow` goes in `~/.local/bin` on Linux and macOS, and in
`%LOCALAPPDATA%\Programs\OpenWork` on Windows. Set `OW_PREFIX` to change the
folder, and `OW_REF` to pick a branch or tag when the script downloads the source.

### Flatpak (Linux)

OpenWork Launcher is also packaged as a Flatpak, `io.github.ciao22king.OpenWork`,
built from source with the manifest in [`packaging/flatpak/`](packaging/flatpak)
and submitted to Flathub. Inside Flatpak the Launcher runs `ow`, the language
tools and the host package manager with `flatpak-spawn --host`, and updates
only the `ow` CLI and the framework; the Launcher itself is updated by
Flathub. See [docs/flatpak.md](docs/flatpak.md) for the permissions, the
build steps and the submission process. The Flatpak workflow
`.github/workflows/flatpak.yml` validates the metadata and builds the
Flatpak in CI.

### Launcher v2 and Store

OpenWork Launcher v2 has a warm new look, a first-run tour, a button for
every `ow` action and a full **Store** with categories, search, filters and
rich project cards. The Store reads the repository packages and the online
index in [`docs/store/index.json`](docs/store/index.json), with an offline
fallback to the local packages. See [docs/launcher.md](docs/launcher.md) for
the views, the actions, the Store and the list of example projects.

A browser preview of the Launcher (simulated actions) is published at
<https://ciao22king.github.io/OpenWork/> via GitHub Pages.

## Android (Termux and Launcher APK)

OpenWork runs on Android with the prebuilt `ow-android-aarch64` binary. In
Termux `scripts/termux-install.sh` downloads it, marks it executable and
installs it in `$PREFIX/bin`. The signed Launcher release APKs bundle the
same CLI and need no root or Termux. When the phone is rooted with Magisk, the
Launcher can request root and run shell commands, compilers and Termux tools
with a built-in Terminal page. See [docs/termux.md](docs/termux.md) for Termux
steps and limits, and [docs/android-root.md](docs/android-root.md) for root.

OpenWork Launcher (`dev.openwork.launcher`) is also prepared for F-Droid. The
`fdroid` product flavor is built from source by F-Droid, never downloads or
installs APKs, does not request `REQUEST_INSTALL_PACKAGES`, and says that the
Launcher, the `ow` CLI and the framework update together from F-Droid. The
fastlane metadata is in [`fastlane/metadata/android/`](fastlane/metadata/android),
the fdroiddata file for the merge request is in
[`packaging/fdroid/`](packaging/fdroid), and [docs/fdroid.md](docs/fdroid.md)
describes the build, the flavor changes and the submission steps. The
workflow `.github/workflows/fdroid.yml` builds and checks the F-Droid APK in CI.

## Use the runner

```sh
ow new hello.ow
ow new my-project --lang python
ow check hello.ow
ow check hello.ow arguments.ow
cat app.ow | ow run - -- first-argument
ow run hello.ow
ow run --time hello.ow
ow run app.ow -- first-argument second-argument
ow fmt app.ow
ow fmt -w app.ow
ow test examples/stdlib_test.ow
printf '40 + 2\n' | ow repl
printf 'Ada\n41\n' | ow run examples/input.ow
ow compile ./my-project
ow compile ./my-project --force
mkdir -p out
ow compile ./my-project -o out/my-app.ow
ow verify out/my-app.ow
ow info out/my-app.ow
ow languages
ow languages --json
```

`ow new --lang <language>` creates a small runnable project for one of the nineteen supported languages: python, javascript, typescript, ruby, perl, php, java, kotlin, csharp, swift, dart, go, c, cpp, rust, lua, r, elixir, shell. See [docs/examples.md](docs/examples.md) for copy-paste examples. See [docs/gui.md](docs/gui.md) for GUI apps: Python (tkinter), JavaScript (local web page) and Rust (native `minifb` window). `ow new demo --lang rust --kind gui` creates a Rust window app, and `ow install rust-gui` installs the **OpenWork Atelier** Rust GUI showcase package from [`packages/`](packages/README.md). Installing a GUI package also creates a clickable desktop icon on Linux, Windows and macOS; `ow launch rust-gui` starts it again and `ow uninstall rust-gui` removes the icon.

`ow new` refuses to overwrite an existing file. Application arguments are
available to the program by zero-based index: `arg(0)` returns the first value.
`ow run -` reads the app from standard input. `ow check` accepts one or more
files and reports every failure. `ow run --time app.ow` prints the run time in
milliseconds on standard error. A syntax error shows its line, its column, and
a caret under the wrong character. `ow fmt app.ow` prints the app with two-space
indentation; `ow fmt -w app.ow` writes the file in place and keeps its line
endings.

The development loop is three commands. `ow test` runs the `fn test_name()`
functions in `*_test.ow` files (searched recursively from the current
folder, or named explicitly), with `assert`, `assert_eq`, `assert_ne`,
`assert_approx` and `assert_snapshot` built-ins; snapshots live in
`__snapshots__` next to the test file and `ow test -u` updates them.
`ow repl` is an interactive session where expressions print their value and
variables, functions and imports persist between lines. `ow run --watch
app.ow` reruns the app when it or a file it uses changes — its imported
modules for a plain `.ow` file, the project sources for a wrapper — and
keeps watching through errors until Ctrl-C. See the development loop
section of [docs/language.md](docs/language.md).

Python and JavaScript dependencies are prepared automatically. A Python
project declares them in PEP 723 inline metadata in the entry file, in
`requirements.txt`, or in `pyproject.toml` (`[project] dependencies`); a
JavaScript or TypeScript project declares them in `package.json`
(`dependencies`, locked by `package-lock.json` when present). The first
`ow run` installs the set once into an isolated environment in the
OpenWork cache (a `venv` for Python, a cached `node_modules` for
JavaScript), announces it on standard error, and later runs reuse it
while nothing changed. `ow run --offline` only reuses a prepared
environment, `ow run --no-deps` skips preparation, `OW_CACHE_DIR` moves
the cache, and `ow clean` removes the prepared environments. `ow compile`
records the dependency manifest hash in the wrapper, so the certificate
covers it, and `ow info` reports the declared set and cache state. A
Python or Node runtime must already be installed; `requires-python` and
`engines.node` are checked and a mismatch is a clear error. See
[docs/dependencies.md](docs/dependencies.md).

`ow compile` creates one `.ow` file for a project, and the project travels
inside it: the entry file, its modules or sources, dependency manifests and
the `assets/` folder are embedded as base64 in the wrapper, checked against
a SHA-256 digest before anything runs, so the single file runs on its own
with no project folder next to it. Build output, dependency folders, hidden
files (secrets such as `.env` never travel) and symlinks are excluded and
reported; `--no-embed` keeps the old reference-only wrapper. An `.ow` app
reads its shipped data with `asset_text`, `asset_bytes` and `assets()`, the
same names in development (from `assets/` on disk) and in the single file.
Other languages extract once into the cache and run from there, automatic
dependencies included. It finds the source
files of every supported language (`.py`, `.js`, `.ts`, `.rb`, `.pl`, `.php`,
`.java`, `.kt`, `.cs`, `.swift`, `.dart`, `.go`, `.c`, `.cc`, `.cpp`, `.cxx`,
`.rs`, `.lua`, `.R`, `.r`, `.exs`, `.sh`, and `.ow` itself) recursively, then writes the project
name, its language, the startup file, and the list of files. It does not
rewrite or translate your code, so you keep
coding normally with your own language and tools. See
[docs/single-file.md](docs/single-file.md).

Apps can declare permissions and secrets in `openwork.toml`
(`[permissions] read/write/env/net/secrets/run`). `ow compile` records
the manifest in the wrapper, the first run of a compiled app asks
consent for that exact app and permission set and remembers the
decision, and the `.ow` built-ins (`read`, `write`, `env`, `open`,
assets, `secret`, and the `http_*` client against the declared
`net` hosts, redirects included) enforce it; other languages only inherit the
declared environment variables and secrets, with no OS sandbox, and
the consent prompt says so. Secret values live in the OS keychain
when available (`ow secret set <app> NAME`, hidden prompt or stdin),
else in a mode-0600 file that the command warns is unencrypted, and
are injected as `secret("NAME")` in `.ow` or as environment
variables elsewhere, never embedded in the app. `ow scan` finds
likely secrets with values redacted (known token shapes, private
keys, hard-coded assignments, `.env` by key name), `ow compile`
warns automatically, and `--strict-secrets` blocks the compile. See
[docs/trust.md](docs/trust.md).

Apps can also run on a schedule and keep a record of every run.
`ow schedule add backup.ow --daily 09:00` (also `--every 1h`,
`--weekly mon 08:30`, `--cron "0 9 * * 1"`, local time with the
system's daylight-saving rules) registers the app with the
background daemon, which `ow schedule install` installs through
the operating system (systemd user unit, launchd, Windows
autostart); without the daemon nothing fires, and the command
says so. Consent for an app that declares permissions is asked
when the schedule is added, never at run time; missed runs are
skipped or run once (`--missed`), overlapping runs are skipped,
and each run has a timeout. `.ow` apps can send a desktop
notification with `notify(title, body)`, and scheduled runs can
notify on success or failure. Every manual and scheduled run is
recorded under `~/.openwork/runs` with its output (known secret
values redacted, 90-day/500-run retention, `ow history`,
`ow logs <id>`); `ow run --report` writes a JSON run report and
`ow run --dry-run` validates check, consent, secrets and
dependencies without executing anything. Crash reporting is off
by default and local even when on (`ow config crash-reporting
on`): a redacted JSON report under `~/.openwork/crashes`, sent
only to an endpoint you configure yourself. See
[docs/automations.md](docs/automations.md).

Every app also gets a data folder of its own
(`~/.openwork/data/<app>`, injected as `OW_DATA_DIR`, returned by
`data_dir()` in `.ow`) that survives recompilation, with a JSON
key/value store (`kv_get`/`kv_set`/`kv_delete`/`kv_keys`, atomic
writes under a lock) and a SQLite database (`db_query`/`db_exec`
with bound parameters, through the system `sqlite3` tool so no
engine is bundled into any build). `ow data list|path|export|import|
backup|restore|clear` manages it, with hash-verified portable
archives. Apps may declare typed arguments (`[[args]]` in
`openwork.toml`: string, number, bool, choice, file, dir, with
defaults, required flags and help); `ow compile` records them under
the certificate, `ow run app.ow -- --count 5` validates them,
`ow run app.ow -- --help` lists them, `.ow` reads `arg("count")`
typed, other languages read `OW_ARG_COUNT`, and the Launcher
renders a form with remembered values before running. See
[docs/data.md](docs/data.md).

An `.ow` app can also call HTTP APIs: `http_get(url[, options])`,
`http_post(url, body[, options])` and
`http_request(method, url[, options])` return a
`{status, headers, body, url}` map, follow redirects, and accept
`headers`, `body`, `json` and `timeout_ms` options. The declared
`[permissions] net` list is enforced — exact hosts, `*`,
`*.example.com` for subdomains only, optional port pins — and
re-checked at every redirect hop, with `Authorization` dropped when
a redirect crosses hosts. Plain `http://` is spoken natively over a
socket; `https://` goes through the system `curl` (config on stdin,
never argv or a shell), the same no-new-dependency choice as SQLite
through `sqlite3`, and a missing curl is a clear error while
`http://` keeps working. Bodies are text, up to 10 MB, errors carry
a redacted URL, and a non-200 status is a response, not an error.
See [docs/http.md](docs/http.md).

To try the language without installing anything, the web playground
runs `.ow` programs in the browser — the real framework compiled to
WebAssembly, with examples, an input box for `input()`, errors with
line numbers and share links that carry the program in the URL
fragment. Its runtime is reduced on purpose: no files, no network,
no kv/db, no secrets, `now()` at the epoch and `os()` reporting
`web`. It is published next to the Launcher preview at
<https://ciao22king.github.io/OpenWork/playground/>; build it
locally with `scripts/build-playground.sh` and serve `playground/`
with any static server. See [docs/playground.md](docs/playground.md).
For a
Python project it chooses `main.py`, then `__main__.py`, then the only `.py`
file; for JavaScript it chooses `main.js`, then `index.js`, then `app.js`, then
the only `.js` file; for Ruby it chooses `main.rb`, then `app.rb`, then the
only `.rb` file; for PHP it chooses `main.php`, then `index.php`, then the
only `.php` file; for Java it chooses `Main.java` with `public static void main`, then the only `.java` with `public static void main`; for C# it requires a `.csproj` file; for Lua it chooses `main.lua`, then `init.lua`, then the only `.lua` file; for Shell it chooses `main.sh`, then `run.sh`, then the only `.sh` file; for Go it uses `main.go` with `package main` (run with
`go run .`), or the only `.go` file (run with `go run <file>`); for C it
uses `main.c`, or the only `.c` file; for C++ it uses `main.cpp`, `main.cc`,
or `main.cxx`, or the only C++ source; for Rust it uses `Cargo.toml` with
`cargo run --quiet`, or the only `.rs` file compiled with `rustc`; for an
OpenWork project it uses `main.ow`, then `app.ow`, then the only `.ow` file,
and the wrapper lists every module the entry file imports. If it cannot
choose, `ow compile` reports the problem instead of guessing. A project that
contains more than one runnable language picks one with the fixed order Python,
JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C,
C++, Rust, Lua, R, Elixir, Shell, OpenWork, and the wrapper records which
language it picked. OpenWork comes last on purpose: a project that already
compiled as another language keeps that language when `.ow` files appear next
to it, and a project made only of `.ow` files compiles to a wrapper that runs
its entry module. Compiling an `.ow` project also checks its whole import
graph, so a missing module or a cycle fails the compile.
`ow run project.ow` compiles C, C++ and Rust first when needed and runs the
result in the project folder, passing the arguments after `--`, and returns the
project's exit code. The project folder is the working directory for runnable
projects. A plain `.ow` file run with `ow run file.ow` uses the current working
directory instead, so use `cd` into the project folder before running it when
relative data paths are involved; `import` paths are the exception, they always
resolve relative to the importing file. `ow run --list project.ow` keeps the old behaviour
and prints the project name and the file list; `--list` and `--time` can be used
together. The default output is a sibling named
after the project directory; use `-o` to choose another `.ow` path. It never
overwrites an existing output unless `--force` is given. Hidden files, hidden
directories, and `target`, `build`, `dist`, `vendor`, and `node_modules` are
skipped. Symbolic links inside a project are not followed, so a link cannot pull
a source from outside the project. Run `ow compile` again after you add or rename
source files. The runner validates the wrapper before it creates the output
file.

## Supported languages

Language | Startup file | What must be installed | Tested in CI
--- | --- | ---
Python | `main.py`, `__main__.py`, or the only `.py` file | Python 3 (`python3` on Debian/Ubuntu, `brew install python` on macOS, `pkg install python` on Termux, `winget install --id Python.Python.3.12 -e` on Windows) | yes
JavaScript | `main.js`, `index.js`, `app.js`, or the only `.js` file | Node.js (`sudo apt install nodejs` on Debian/Ubuntu, `brew install node` on macOS, `pkg install nodejs` on Termux) | yes
TypeScript | `main.ts`, `index.ts`, `app.ts`, or the only `.ts` file | Node.js + tsc (`npm install -g typescript`) | yes
Ruby | `main.rb`, `app.rb`, or the only `.rb` file | Ruby (`sudo apt install ruby`, `brew install ruby`, `pkg install ruby`) | yes
Perl | `main.pl`, `app.pl`, or the only `.pl` file | Perl (`sudo apt install perl`, `brew install perl`, `pkg install perl`) | yes
PHP | `main.php`, `index.php`, or the only `.php` file | PHP (`sudo apt install php-cli`, `brew install php`, `pkg install php`) | yes
Java | `Main.java` with `public static void main`, or the only `.java` with `main` | JDK (`sudo apt install default-jdk`, `brew install openjdk`, `pkg install openjdk-17`) | yes
Kotlin | `Main.kt`, `main.kt`, or the only `.kt` file | Kotlin (`brew install kotlin`, SDKMAN, <https://kotlinlang.org/docs/command-line.html>) | yes (separate job)
C# | a `.csproj` file (required) | .NET SDK (`sudo apt install dotnet-sdk-8.0`, `brew install dotnet`, `winget install --id Microsoft.DotNet.SDK.8 -e`) | yes
Swift | `main.swift`, or the only `.swift` file | Swift (Xcode Command Line Tools on macOS, <https://swift.org/install/> on Linux) | yes (macOS, separate Linux job)
Dart | `main.dart`, `bin/main.dart`, or the only `.dart` file | Dart (<https://dart.dev/get-dart>) | yes (separate job)
Go | `main.go` with `package main`, or the only `.go` file | Go (`sudo apt install golang-go`, `brew install go`, `pkg install golang`) | yes
C | `main.c`, or the only `.c` file | a C compiler (`cc`, or `CC`) | yes
C++ | `main.cpp`, `main.cc`, `main.cxx`, or the only C++ source | a C++ compiler (`c++`, or `CXX`) | yes
Rust | `Cargo.toml`, or the only `.rs` file | Rust (`rustup`, <https://rustup.rs/>) | yes
Lua | `main.lua`, `init.lua`, or the only `.lua` file | Lua (`sudo apt install lua5.4`, `brew install lua`, `pkg install lua54`) | yes
R | `main.R`, `app.R`, or the only `.R`/`.r` file | R (`sudo apt install r-base-core`, `brew install r`, `pkg install r-base`) | yes
Elixir | `main.exs`, `app.exs`, or the only `.exs` file | Elixir (`sudo apt install elixir`, `brew install elixir`, `pkg install elixir`) | yes
Shell | `main.sh`, `run.sh`, or the only `.sh` file | Bash (usually already installed) | yes

Swift packages (`Package.swift`) are not supported: OpenWork runs a single
`.swift` file with `swift <file>` and `ow compile` ignores the package manifest.
Elixir projects must use an `.exs` script; `ow compile` refuses a project with
only compiled `.ex` files and says so.

The fixed language order is Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell, OpenWork. The CI runs a small real project for every supported language: Swift runs on macOS and in its own Linux job, and Dart and Kotlin run in the separate `sdks` job. C, C++ and
Rust are compiled before running; the binary is stored in a system temporary
cache next to the project and is never written over a user file. A rebuild
happens only when the contents of a source or a project file changed, so a
file system with one-second timestamps cannot hide an edit; compilation and its
duration are reported on standard error. Cache folders of a project that moved
are removed on a later run.

### Certificate

`ow compile` also writes `certificate.json` next to the `.ow` file. Like the
`Info.plist` of a macOS application, it describes the app: the file name, the
project name, the size in bytes, the SHA-256 digest, the creation time in UTC,
and the version of `ow` that built it. A signature covers those fields. The layout is at format version 3.

`ow verify app.ow` reads the `.ow` file and its `certificate.json`, then
reports `OK` when both still match. It accepts more than one file, like
`ow check`. It fails with a clear message when a byte of the `.ow` file
changed, when the certificate itself was edited, when the format is not
supported, or when a certificate field is missing or invalid. A renamed `.ow` file no
longer matches its certificate: run `ow compile` again.

`ow info app.ow` prints the fields of the certificate, the language recorded in
the wrapper and the tool it needs, then says if the app still matches. Use it to
read the digest and the build time of an app, even when the app changed.
`ow languages` lists every supported language, its extensions and startup file,
the tool it needs, whether that tool is installed, and how to install it.
`ow languages --json` prints the same data as JSON. `ow languages --wide`
forces the wide table. When the output is not a terminal, `ow languages`
prints tab-separated fields.
`ow run --show-command app.ow` prints the working directory and the exact
command on standard error, then runs the app.

`ow run app.ow` prints a warning on standard error when its `certificate.json`
no longer matches the app. The certificate is read as strict JSON: a duplicate
key, an unknown escape, or text after the object is an error, not a guess. It still runs the app; use `ow verify` when you want
a failure.

The key of the signature is in the runner, so it is not a secret. The check
shows an accidental or casual change. It does not prove who built the file.
Put the `.ow` file and its `certificate.json` in the same directory, because
`ow verify` finds the certificate by the app file name. A folder has room for
one certificate, so keep each app in its own folder. `ow compile --force` will
not replace a certificate that names another app: use `-o` to write the new app
in another folder.

Try the included examples:

- `ow run examples/hello.ow`: variables, arithmetic, and control flow.
- `ow run examples/arguments.ow -- Ada`: command-line arguments.
- `ow run examples/loops.ow`: `break` and `continue` in a loop.
- `ow run examples/for.ow`: a `for` loop over a number range.
- `ow run examples/strings.ow`: text and number helpers.
- `ow run examples/functions.ow`: functions and recursion.
- `ow run examples/lists.ow`: lists and indexing.
- `printf 'Ada\n41\n' | ow run examples/input.ow`: standard input.
- `ow run examples/stdlib.ow`: maps, JSON, sorting, and dates.
- `ow run examples/modules/main.ow`: a program split over three files with `import`.
- `ow test examples/stdlib_test.ow`: tests with assertions and a snapshot.

## `.ow` language

The complete reference is in [docs/language.md](docs/language.md): variables, types, operators, statements, functions, `try`/`catch`, input/output, files, errors, and every built-in. The standard library covers maps, JSON (`json_parse`/`json_stringify`), CSV (`csv_parse`/`csv_stringify`), file writing (`write`/`append_text`), `sort`/`reverse`, `random`/`random_int`, UTC dates (`now`, `format_date`, `format_time`), per-app data (`kv_*`, `db_*`, see [docs/data.md](docs/data.md)) and an HTTP client (`http_get`/`http_post`/`http_request`, see [docs/http.md](docs/http.md)). The [web playground](docs/playground.md) runs the same language in the browser with a reduced runtime.

A taste:

```ow
let person = {"name": "Ada", "scores": [30, 10, 20]}
print person["name"]
print sort(person["scores"])
print json_stringify(person)
```

## Embed the framework

Add the local framework crate to a Rust project:

```toml
[dependencies]
openwork-framework = { path = "../OpenWork/framework" }
```

```rust
use openwork_framework::{compile, Runtime};

let program = compile("print \"Hello from Rust\"")?;
Runtime::default().execute(&program, &[], &mut std::io::stdout())?;
# Ok::<(), Box<dyn std::error::Error>(())
```

A Rust host can give `input()` its own reader with
`Runtime::with_input(Box::new(reader))`; `execute` takes `&mut self`.
`Runtime::execute_tests` runs a program's `test_*` functions with captured
output, and `Session` is the incremental evaluator behind `ow repl`:
variables, functions and imports persist from one `eval` chunk to the
next. The
program runs on a dedicated thread with a large stack, so deep recursion
reaches the call-depth limit instead of overflowing the host stack; the
output writer and the input reader must therefore be `Send`.

The current runtime focuses on portable console apps. Native GUI toolkits
and OS sandboxing are not included; networking is the HTTP client in
[docs/http.md](docs/http.md), and the same framework also runs in the
browser as the [playground](docs/playground.md).

## Delivering a project

To give a project to another person, send these two things together:

- the project folder, with its sources and project files;
- the `.ow` file created by `ow compile`.

You do not need to send the cache: `ow` rebuilds it in the temporary folder
(`<temp>/openwork-<user>/<hash>`). The hash depends on the real path of the
project, so the first run after a move rebuilds and says so.

The person who receives the project needs the language tools (compiler or
interpreter) that `ow info` names. `ow info app.ow` also prints the project
folder the wrapper points to, the language, and the tool it needs.

If the wrapper is moved alone or the project folder is deleted, `ow run` prints
a clear message and asks you to compile again. Wrappers with absolute project
paths keep working while the folder still exists.

## Release assets (GitHub Actions)

When a tag `v*` is pushed, `.github/workflows/release.yml` publishes the CLI
binaries as direct files with stable names, with no zip and no compile step
for the user: `ow-linux-x64`, `ow-windows-x64.exe`, `ow-macos-x64`,
`ow-macos-arm64` and `ow-android-aarch64`. `.github/workflows/launcher.yml`
publishes the Launcher packages built from `launcher/`: the signed release
APKs `openwork-launcher-<version>-universal-release.apk` and
`openwork-launcher-<version>-aarch64-release.apk`, plus the desktop `.deb`,
AppImage, `.exe` and `.dmg` packages. The Launcher downloads the direct CLI
binary for its system and architecture from the latest release and marks it
executable. The Android signing key and update rules are described in
[launcher/README.md](launcher/README.md).

On Windows you can also register `.ow` files with the bundled runner by
running `register-ow-windows.bat` as Administrator; after that, double-clicking
any `.ow` file opens it with `ow open` through the background daemon
(`ow service`). See [docs/daemon.md](docs/daemon.md).

## Single binary

The Go translator is now linked into the `ow` binary as a static C library
(built automatically by `runner/build.rs` via `go build -buildmode=c-archive`).
`ow compile` no longer needs a separate `ow-translate` executable.

## Translator command line

`ow-translate <directory>` scans a project directory for supported source files
(`.py`, `.rs`, `.go`, `.c`, `.cc`, `.cpp`, `.cxx`) and prints the generated
OpenWork wrapper to stdout.

```text
ow-translate --help      show usage and exit 0
ow-translate --version   print the version and exit 0
```

An unknown option (anything starting with `-` that is not listed above) is
rejected with an `invalid option` message and exit code 1.


## FAQ

**What is OpenWork?** A single-file app runner: one `.ow` file runs on Windows, macOS, Linux and Android.

**How is it different from a script?** `.ow` apps carry permissions, signing, dependencies and data in one file, and run in the OWSAP sandbox.

**Can it translate my code?** Yes. OWToO translates Python, JavaScript, Go and 16 other languages into `.ow`, with honest coverage reporting.

**Is it free and open source?** Yes, Apache-2.0.

## Community

Join [r/OpenWorkRunner](https://www.reddit.com/r/OpenWorkRunner/) for announcements, help, showcases and discussion.

Community guidelines: be civil, no spam, stay on topic, and share code safely — explain what your `.ow` app does and which permissions it needs before asking anyone to run it. Use the Announcement, Help, Showcase and Discussion flairs, include your OpenWork version and OS in bug reports, and never post malicious scripts or secrets.
