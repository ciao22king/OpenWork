# Changelog

## 0.0.5 - 2026-12-22

- **Package-manager update switch and Snap packaging**: `OPENWORK_DISABLE_UPDATES=1` disables the Launcher's built-in update check/install entirely (no GitHub check, no self-replacement); the Updates page then says updates are managed by the package manager and hides the automatic-update switch. `snap/snapcraft.yaml` (canonical location for build.snapcraft.io, strict confinement, Launcher GUI + `ow` CLI) sets it in both apps. The Launcher black-screen fix (Tauri `custom-protocol` feature) ships in this version.

- **CSV in the standard library, and `ow data verify` restore drills**: new `.ow` built-ins `csv_parse(text[, options])` and `csv_stringify(rows[, options])` (hand-written RFC 4180 reader/writer, no new dependencies; quoted fields, doubled quotes, embedded newlines, CRLF, one-character `delimiter` option for `;`/TSV, `headers: true` returns a list of maps with short rows padded and long rows refused, maps stringify with the first row's keys as the header, unknown keys and mixed row kinds are errors, 10 MB input cap). Registered in the parser arity table, the framework analysis table (73 built-ins, so `ow lsp` offers them), the VS Code extension (built-in table, test count, and the TextMate grammar, which now highlights every built-in instead of an older subset), `docs/language.md`, `examples/csv.ow` with an `ow test` case, and `scripts/test-cli.sh`. `ow data verify <app> [file.owdata]` proves a backup can actually be restored without touching current data: every path and SHA-256 is checked, the archive is extracted into a throwaway staging folder, the extracted files are re-read and re-hashed, and staging is always removed; with no file it verifies the latest backup. Help, shell completions, `docs/data.md` and `scripts/test-cli.sh` (good archive verifies, tampered archive fails) included.

- **Language server (`ow lsp`)**: a hand-written LSP server over stdio (JSON-RPC, `Content-Length` framing, framework JSON, no new dependencies) serving diagnostics from the real `ow check` validation on open/change/save (imported-module problems published on the module URI and cleared when fixed), hover for built-ins/keywords/file symbols/`alias.member`, completion (keywords, all 71 built-ins with parameter snippets, file symbols, module exports after `alias.`), go-to-definition (same file, import alias to module, member into module), document symbols and `ow fmt` formatting; references and rename are absent from the capabilities. Full-text sync, UTF-16 positions converted from the framework's character columns, unknown methods and malformed JSON get clean JSON-RPC errors without stopping the server, 16 MiB message cap, logging only with `OW_LSP_DEBUG`. The framework gained a public analysis API (`analyze_source`, `builtins`, `keywords`, `format_source`, now shared by `ow fmt`). The VS Code extension starts the server with a hand-written client (`openwork.useLanguageServer`, default on, no `vscode-languageclient`) and falls back to its built-in providers and `ow check` when `ow` is missing or old. See `docs/lsp.md`.
- **Per-app updates with rollback, packaging channels, signing pipeline**: an app declares `version` and an `[update]` source in `openwork.toml` (JSON manifest URL with required `sha256`, optional publisher `certificate_url` and notes; or `github = "owner/repo"` with an asset pattern, checksum from the release asset digest or `SHA256SUMS`, unverifiable releases refused), recorded in the wrapper under the certificate at compile time and shown by `ow info`; store packages declare `update_url`/`update_github`/`update_asset` in `package.toml`. `ow update <app>|--all [--check] [--yes]` compares versions with a hand-written semver comparison (prereleases included), downloads through the system `curl` (`file://` works for local testing), and installs only after the checksum matches, the certificate matches when provided, the new file passes `ow check`, and changed permissions get fresh consent — never a silent grant. The previous version is kept under `~/.openwork/updates/<app>`, a failed post-update check restores it automatically, `ow rollback <app>` restores it by hand (again to go forward), per-app data and vault secrets are never touched, and every update/rollback lands in `ow history` (trigger `update`). Compiled apps register in `~/.openwork/apps.tsv` for `--all`; nothing updates itself unless `app_updates = auto` in config lets the daemon check daily (permission changes still block). `scripts/release-channels.py` regenerates winget, Scoop, Homebrew (tap formula), Flatpak pin and metainfo from a published GitHub release with verified hashes only (dry-run diff by default, `--write` to apply, no submission automation: winget-pkgs/Homebrew/Flathub/F-Droid requests stay human). `scripts/sign-release.sh` signs what the maintainer's configured credentials allow — Windows Authenticode with timestamp, macOS codesign hardened runtime + notarytool + stapler, minisign/GPG-signed `SHA256SUMS` — and reports every skip plainly; `scripts/verify-release.sh` and `ow verify <asset>` (against a neighbouring `SHA256SUMS`) check downloads and say when a signature could not be checked. Certificate/account requirements and costs are documented in `docs/release.md`; none exist yet and they must be the maintainer's own. No new dependencies.
- **Web playground**: `playground/` runs `.ow` programs in the browser — the real framework compiled to WebAssembly (`playground/wasm/`, a standalone crate excluded from the workspace, hand-written C ABI, no wasm-bindgen and no JavaScript dependencies) behind a static page (`index.html` + `playground.js`, `ow.wasm` about 370 KB and gitignored, built by `scripts/build-playground.sh`). Four examples (hello, standard library, functions, input), Run button or Ctrl+Enter, `input()` from the page's input box, errors with line numbers keeping earlier output, and share links carrying the program as base64url in the `#code=` URL fragment (never sent to a server). The runtime is reduced on purpose: no files, no network (`http_*` is a clear error), no notifications, no kv/db, no secrets or arguments, `now()` returns the epoch, `os()` returns `web`, and `random` is seeded by the page per run; on `wasm32` the C logic core is replaced by an identical Rust fallback and `build.rs` skips `cc`. `playground/test/playground.test.mjs` tests the shipped glue against the real `ow.wasm` in Node (8 tests). The `Web preview` workflow also builds the playground and publishes it under `playground/` on the GitHub Pages site next to the Launcher preview, triggered by `playground/**`, `framework/**` and `scripts/build-playground.sh` changes too. See `docs/playground.md`. No new dependencies.
- **HTTP client and enforced `net` permission**: new `.ow` built-ins `http_get(url[, options])`, `http_post(url, body[, options])` and `http_request(method, url[, options])` return `{status, headers, body, url}` (header names lower-case, repeats joined with a comma and a space, final URL after redirects); options are `headers` (map of text), `body`, `json` (serialized with `Content-Type: application/json`) and `timeout_ms` (default 30000, maximum 600000, one budget for the whole call). A non-200 status is a response, not an error; failures are catchable runtime errors with the URL redacted (no query string, no credentials, no header values). Redirects 301/302/303 become `GET` without a body, 307/308 keep method and body, at most 5 hops, and `Authorization` is dropped when a redirect crosses to another host or port. Request and response bodies are text up to 10 MB, `Accept-Encoding: identity` (no decompression), only `http`/`https` URLs without credentials, and `Host`/`Content-Length`/`Transfer-Encoding`/`Connection` cannot be overridden. Plain `http://` is native HTTP/1.1 over a socket (chunked and content-length bodies); `https://` goes through the system `curl` with its config on stdin — never argv, never a shell, so tokens stay out of `ps` and logs — the same choice as SQLite through `sqlite3`: no hand-written TLS and no new dependency or vendoring burden for the Flatpak/F-Droid/Android builds (`OW_CURL` overrides the binary; without curl, `http://` works and `https://` errors with install instructions). `[permissions] net` is now enforced for these built-ins: exact host, `*`, `*.example.com` for subdomains only (apex declared separately), optional port pin (`host:8443`), re-checked at every redirect hop; apps without a manifest stay legacy-unrestricted, and non-`.ow` apps remain ungated (no OS sandbox, said plainly in `docs/trust.md`). VS Code built-in table now lists all 71 built-ins. See `docs/http.md`. No new dependencies.
- **Per-app data and declared arguments**: every app gets a data folder `~/.openwork/data/<app>` (`OW_HOME` respected, mode 0700, created lazily), named after the app like the secret vault so it survives recompilation (same-name apps share it, documented), injected as `OW_DATA_DIR` for every language and returned by the new `.ow` built-in `data_dir()`. With a permission manifest the folder is the app's sandbox: `kv_*`, `db_*` and `read`/`write` inside it are always allowed and `OW_DATA_DIR`/`OW_ARG_*` are never scrubbed, while everything outside stays gated. New key/value built-ins `kv_get(key[, default])`, `kv_set`, `kv_delete`, `kv_keys([prefix])` store JSON values in `kv.json` with atomic tmp+fsync+rename writes under a cross-process lock (stale-lock takeover), 512-character keys, a 10 MB store limit, and corruption reported with a `kv.json.bak` copy instead of a silent reset. New SQLite built-ins `db_query(sql[, params])` (rows as maps with SQLite types, 10,000-row/10 MB limits) and `db_exec(sql[, params])` (one transaction, rollback on error, `changes`/`last_insert_rowid`) run on `data.db` in WAL mode through the system `sqlite3` tool — deliberately not a bundled engine, so Flatpak/F-Droid/Android vendoring gains no new dependency; parameters bind through the tool's `.parameter` table (strings as `char(...)`, never interpolated), a missing tool errors with per-platform install instructions (`OW_SQLITE3` overrides), and calls time out after 10 seconds. `ow data list|path|export|import|backup|restore|clear` manages the folder: `.owdata` archives carry a per-file SHA-256 manifest (lock/tmp excluded, SQLite WAL files included, symlinks never followed), import verifies hashes and paths before writing, stages and swaps, and refuses to replace existing data without `--force`; restore/clear ask first unless `--yes`. Apps may declare typed arguments with `[[args]]` in `openwork.toml` (string/number/bool/choice/file/dir, label, default, required, choices, help; validated at compile time, recorded in the wrapper under the certificate, shown by `ow info` text and JSON): `ow run app.ow -- --count 5 --verbose` validates types, choices, file/dir existence, unknown flags and required arguments, `--help` after `--` prints generated help without running or asking consent, positional arguments keep working through `arg(index)` and the new `args()`, `.ow` reads `arg("count")` typed, other languages read `OW_ARG_COUNT`, and the Launcher renders a form (checkbox, dropdown, number, path fields) with validation and per-app remembered values. `ow test` uses a throwaway data folder per file. Rust hosts get `Runtime::with_data_dir`/`with_typed_args` (also on `Session`) and `parse_json`/`stringify_json`. VS Code built-in table now lists all 68 built-ins. See `docs/data.md`. No new dependencies.
- **Automations: scheduling, notifications, run history, reports, dry runs, opt-in crash reports**: `ow schedule add <app.ow> (--every 1h | --daily 09:00 | --weekly mon 09:00 | --cron "0 9 * * 1")` with a hand-written, validated 5-field cron parser (lists, ranges, steps, names, classic day-of-month/day-of-week rule) in local time, the offset including DST asked from the operating system per candidate time (spring-forward gap skipped, fall-back first occurrence, `OW_TZ_OFFSET_MINUTES` pins it); `list [--json]`, `remove`, `enable`, `disable`, `run-now`, and `install`, which installs the existing background daemon through the OS (systemd user unit, launchd, Windows autostart) because the daemon is the scheduler engine — without it nothing fires and the commands say so. Missed runs are skipped by default or run once (`--missed run-once`, never a burst), overlapping runs are skipped via a cross-process marker, each run has a timeout (default 1h, whole process tree stopped, exit 124), and consent for a compiled app declaring permissions is asked at `add` time, never at run time: a changed app fails in the history instead of prompting, and declared vault secrets are injected as usual. New `.ow` built-in `notify(title, body)` (notify-send, osascript, PowerShell toast, termux-notification; arguments never shell-interpolated; failure is `false`, never an error; `notify = true` in `[permissions]` when the app declares them; `OW_NOTIFY=off`, `OW_NOTIFY_LOG` for headless use), plus automatic scheduled-run notifications (`--notify never|always|success|failure`, default failure) with a log fallback. Every manual and scheduled run is recorded under `~/.openwork/runs` (app, hash, trigger, start, duration, exit code, captured stdout/stderr capped at 256 KiB per stream, known secret values redacted, mode 0600) with `ow history [app] [--limit] [--json] [--prune]` and `ow logs <run-id>`, retention `history_days`/`history_max` (90/500) and `history = off`/`OW_NO_HISTORY=1` to disable; watch, test, repl, `--list`, dry runs and stdin apps are not recorded. `ow run --report`/`--report-file` writes a JSON run report (permissions, dependencies, embedded bundle, outcome), and `ow run --dry-run` validates check, bundle, consent state, declared secrets and dependency handling without executing anything (exit 0 ready, 1 problems). Crash reporting is off by default (`ow config crash-reporting on|off|status`, `ow config set <key> <value>` is new): when on, a failed recorded run writes a redacted local JSON report under `~/.openwork/crashes` (ow version, OS/arch, app name and hash, language, trigger, exit code, redacted error tail; no source, secrets, environment or full paths), sent only to a user-configured `crash_endpoint`, never to an OpenWork server. VS Code built-in table now lists all 60 built-ins. See `docs/automations.md`. No new dependencies.
- **Trust: permissions, consent, secrets and secret scanning**: an app declares `[permissions]` in `openwork.toml` (`read`/`write` path patterns, `env` and `secrets` names, `net` hosts, `run` commands). `ow compile` records the manifest in the wrapper under the certificate and `ow info` shows it; the first run of a compiled app asks consent for that exact wrapper plus permission set, remembers the decision in `~/.openwork/trust.tsv` (`ow trust list|forget`, `--yes`/`--deny`, `OW_TRUST_YES` for CI), and a non-terminal first run is refused instead of guessing. Enforcement is real where `ow` controls access: the `.ow` built-ins `read`, `write`, `append_text`, `env`, `open`, `asset_text`, `asset_bytes`, `assets()` and the new `secret(name)` check the manifest (paths canonicalized, so symlinks do not escape an allowed folder), and other languages only inherit declared environment variables, declared secrets and a small essential set. There is no OS sandbox and the consent prompt says so for non-`.ow` apps; apps without a manifest keep the legacy unrestricted behaviour, labelled as such by `ow info`. Per-app secrets are managed with `ow secret set|list|remove <app> [NAME]` (hidden prompt or stdin, never argv; names only in `list`), stored in the OS keychain when available (`secret-tool`, macOS `security`, Windows DPAPI) with an honestly-labelled unencrypted mode-0600 file fallback (`OW_SECRET_BACKEND`, `OW_HOME`), and injected as `secret("NAME")` or environment variables, never embedded or logged. `ow scan [path] [--json]` finds likely secrets with hand-written matchers (AWS, GitHub, `sk-` keys, Slack, Google, JWT, private keys, URL passwords, hard-coded assignments, `.env` by key name, embedded wrapper sources), always redacted, exit 1 on findings, with `ow:allow-secret` and `.owignore-secrets` allowlists; `ow compile` scans automatically and `--strict-secrets` blocks. Rust hosts get `Permissions`/`RunPermission` with `Runtime::with_permissions`/`with_secrets` (also on `Session`). See `docs/trust.md`. No new dependencies and no home-grown cryptography.
- **Single-file apps**: `ow compile` now embeds the project in the wrapper by default, so one `.ow` file runs on its own with no project folder next to it. An `.ow` project embeds its entry, imported modules and `assets/` folder and runs in memory (errors keep the original file and line, working directory is where the single file sits); other languages embed the whole project including dependency manifests, extract once into the cache keyed by the bundle digest, and run from there with automatic dependencies as usual. The payload is base64 in comment lines with per-file SHA-256 and a bundle digest checked before anything runs, so a hand-edited payload is refused; the certificate still covers the whole wrapper. Build output, dependency folders, hidden files (`.env` never travels), symlinks and generated files are excluded and reported; limits are 2,000 files, 10 MB per file, 32 MB total, with no compression. `--no-embed` keeps the old reference-only wrapper, and old wrappers keep running. New asset built-ins `asset_text(name)`, `asset_bytes(name)` and `assets()` read the `assets/` folder in development and the embedded copy after compiling, so the same code runs in both worlds; `ow check`, `ow verify` and `ow info` (text and JSON) work on a received single file without its certificate or project folder, and `ow run --watch` watches the wrapper itself. Rust hosts get `compile_embedded`/`check_embedded` and `Runtime::with_assets`/`with_asset_dir` (also on `Session`). See `docs/single-file.md`. No new dependencies.
- **Automatic Python and JavaScript dependencies**: `ow run` prepares the declared dependencies once into an isolated cache environment and reuses it while nothing changed. Python reads PEP 723 inline metadata, `requirements.txt` (with `-r` includes and index options) and `pyproject.toml` `[project] dependencies`, installs them with pip into a `venv`, and runs the app with that Python; JavaScript/TypeScript reads `package.json` `dependencies` (locked by `package-lock.json` through `npm ci`), installs into a cached `node_modules` (project scripts are never run), finds it through `NODE_PATH` for CommonJS and a managed `node_modules` link for ES modules, and uses a declared `typescript` dependency as the project's `tsc`. The cache key hashes the declarations, local path dependency contents, runtime/installer versions and platform; builds are atomic under a lock, installs are announced on standard error and time out (default 600 s, `OW_DEPS_TIMEOUT_SECS`). `--offline`/`OW_OFFLINE` only reuses prepared environments (local dependencies still install), `--no-deps`/`OW_NO_DEPS` restores the old behaviour, `OW_CACHE_DIR` moves the cache, `ow clean` removes prepared environments, and `ow doctor`/`ow info` report cache and dependency state. `ow compile` records the manifest hash in the wrapper (`let dependencies = "python:<sha256>"`), covered by the certificate. `requires-python`/`engines.node` are validated against the installed runtime; downloading standalone toolchains is a documented reserve (see `docs/dependencies.md`). No new dependencies.
- **VS Code extension** in `editors/vscode/` (publisher `openwork`, not yet published): syntax highlighting for the full `.ow` language including interpolated strings, maps, and module imports; snippets; hover and completion for all 60 built-ins and the keywords; diagnostics from `ow check` on open and save, including errors inside imported modules; formatting through `ow fmt`; run, watch, check, test, and REPL commands; and an OpenWork activity-bar sidebar with the `ow` status and quick actions, the workspace examples grouped by folder, and a Compile / Project view (compile, verify, info, languages). No runtime dependencies; unit tests cover the check-output parser, the built-in table, and the sidebar model.
- **Development loop: `ow test`, `ow repl`, `ow run --watch`**: `ow test` discovers `*_test.ow` files recursively (or takes files/folders explicitly) and runs each top-level `fn test_name()` in definition order, isolated per file with empty standard input and captured output shown on failure or with `--verbose`; `--json` reports for scripts and CI, and the exit code is 0/1. New assertion built-ins `assert`, `assert_eq(expected, actual)`, `assert_ne`, `assert_approx` (each with an optional message) and `assert_snapshot(name, text)`, compared against `__snapshots__/<file>-<name>.snap` next to the test file with a line diff on mismatch and `ow test -u` to update. A function call can now stand alone as a statement, discarding its value. `ow repl` is an interactive session (expressions print their value, variables/functions/imports persist, multiline blocks, `:help`/`:clear`/`:quit`, errors do not end the session; piped input runs without prompts and exits 1 if a chunk failed), built on a new framework `Session` API; Rust hosts also get `Runtime::execute_tests`, `Runtime::with_snapshots` and `Program::source_files`. `ow run --watch` reruns on change with polling and debounce, no new dependencies: a plain `.ow` file watches its import graph (including modules that do not exist yet), a wrapper watches its project sources and manifests for every language, and errors never stop the watcher. Help, shell completions, docs and an example test file included.
- **Modules for `.ow`**: `import "lib/util.ow" as util` at the top level of a file brings in another `.ow` file; its top-level variables and functions are reached as `util.name` and `util.name(...)`, and `person.name` now also reads a map key. Paths resolve relative to the importing file (`../` allowed, absolute paths refused), each module runs once however many files import it, cycles are an error that shows the chain, and namespaces stay apart: a module sees its own globals and imports, never the importer's or the caller's locals. Alias collisions are errors, never silent shadowing. `ow check` validates the whole import graph, runtime errors inside a module name that file and line, and a program from standard input resolves imports against the current folder. `ow compile` now accepts `.ow` projects (`main.ow`, `app.ow`, or a single `.ow` file): the wrapper lists every module, compiling checks the graph first, and running the wrapper runs the entry module from the project folder, also after moving the folder. Rust hosts get `compile_file`, `check_file` and `compile_with_base`; `Error` gained a `source` field naming the file an error belongs to. Limits: 256 modules, import chains 32 deep, 16 MB of source in total. No new dependencies.
- **Standard library for `.ow`**: maps (`{"name": "Ada"}` literals, `put`/`remove`/`keys`/`values`/`has`/`merge`, `for` over keys, insertion order kept), a `null` value, JSON (`json_parse`/`json_stringify`, with a pretty-printing option), file writing (`write`/`append_text`, returning bytes written), `sort`/`reverse`, `random`/`random_int` (seeded from the operating system, not cryptographic; Rust hosts can seed deterministically with `Runtime::with_random_seed`), and UTC dates (`now`, `format_date`, `format_time`). No new dependencies: the JSON reader/writer and the calendar math are hand-written in the framework.
- **Deep recursion no longer crashes debug builds**: a program that recursed close to the 384-call limit overflowed the native stack in a debug build and died with a segmentation fault instead of reporting `function call depth limit exceeded`. `Runtime::execute` now runs the program on a dedicated thread with a large stack, so the limit is reached and reported the same way in debug and release builds, whatever stack the host called from. For Rust hosts this means the output writer and the `with_input` reader must be `Send` (a `StdoutLock` is not; pass `std::io::stdout()` instead).
- **Test suite no longer blocks on stdin**: two framework tests read the test runner's real standard input and hung the whole suite whenever stdin was open and not at end of file. They now inject an empty input reader, and the end-of-file behavior of `input()` is asserted exactly.
- **Launcher v0.0.4 improvements**: clearer first-run onboarding with exact install commands per system, readable errors with copyable technical details, terminal command history (up/down arrows), visible keyboard focus, and a web preview rebuilt with the new changes.
- **Background daemon (`ow service`)**: `ow` now ships a permanent background daemon that opens `.ow` apps without the Launcher. `ow service install|uninstall|start|stop|restart|status|run` manages it (systemd user unit with `Restart=always` on Linux, launchd `KeepAlive` on macOS, Run key + scheduled task on Windows, autostart fallback where needed). `ow register` now associates `.ow` files with `ow open`, which sends the path to the daemon over a local socket (or starts it first). Logs go to `~/.openwork/logs/daemon.log` with simple rotation. The Launcher Settings page gained a Background service card with status/install/uninstall buttons. See `docs/daemon.md`.
- **Launcher v2 rebrand**: new warm identity (paper `#FBF7F2`, clay `#B4553A`, honey `#D3913C`, olive `#5B7A52`, ink `#241C16`), new app icon for desktop, Android, Windows, macOS, Flatpak and favicon, serif display headings, rounded cards, toasts, light transitions and a light and dark theme. New three-step first-run tour: welcome, environment check with the exact command for each missing tool, projects folder. New sidebar with Home, Store, My projects, Build & run, Installed, Favorites, Activity, Environment, Updates, Terminal, Settings and Help & docs, plus a command palette (`Ctrl+K`), favorites, activity log, global search and keyboard shortcuts.
- **Launcher actions in the GUI**: New project (language, type GUI/CLI/web/library, template), Check, Verify, Info, Validate, Format, Build, Run, Package `.ow`, Install, Launch, Uninstall, Doctor, Register, Update and Clean. Each action shows the exact `ow` command, streams the output, marks the current step and keeps the full log in a collapsible panel. Drag-and-drop, Terminal, Android root and desktop icons are kept.
- **Store**: replaces the old Packages page. Categories, text search, language and type filters, sorting, rich cards with preview, metadata, files, dependencies, commands and Install, Run, Open folder, Uninstall and Details actions. Catalog from the local packages merged with `docs/store/index.json` and an offline fallback. Added eight example projects (`maze`, `csv-insights`, `chiptune`, `flashcards`, `snippet-vault`, `fractal`, `textkit`, `pixel-board`) and enriched the metadata of the existing packages. Added `scripts/build-store-index.py`, the generated index and preview cards, and `docs/launcher.md`.
- **F-Droid**: added the `fdroid` product flavor of OpenWork Launcher (`dev.openwork.launcher`). The F-Droid build is compiled from source, has no release signing config, does not request `REQUEST_INSTALL_PACKAGES`, removes the update `FileProvider`, and never downloads or installs APKs. Settings still checks versions on GitHub, shows the F-Droid update note and hides the automatic update switch; the `ow` CLI and the framework are bundled and update with the app from F-Droid. Added fastlane metadata for `en-US` and `it-IT` (title, descriptions, changelog for versionCode 4, icon and 1080x1920 phone screenshots), the fdroiddata file and submission steps in `packaging/fdroid/`, `docs/fdroid.md`, and the `scripts/fdroid-prebuild.sh` prebuild script. New workflow `.github/workflows/fdroid.yml` builds `assembleFdroidRelease` and checks the APK (package, version, SDK levels, permissions, four ABIs, bundled libraries, F-Droid text, unsigned).

## 0.0.3 - 2026-12-19

OpenWork 0.0.3 adds automatic updates in the Launcher and exact package
hints for missing tools on each system. It ships the signed Android Launcher
APK for version 0.0.3 (versionCode 3), the desktop packages and the CLI
binaries.

### Added in 0.0.3

- **Updates in Settings**: the Launcher checks
  `github.com/ciao22king/OpenWork/releases/latest`, compares the installed
  version with the latest stable `vX.Y.Z` release, and shows if a new version
  is available. The **Check for updates** button checks again at any time.
- **Automatic update**: the **Update automatically** switch is on by default.
  On startup the Launcher checks in the background and installs a new release
  without extra clicks. The switch is saved with the other Launcher settings.
- **Install by package format**: Linux Mint and Ubuntu install the `.deb`
  with `dpkg` (with a password prompt when needed), an AppImage is replaced in
  place, Windows runs the setup `.exe`, macOS copies the app from the `.dmg`
  to Applications, and Android downloads the signed universal APK and opens
  the Android installer. If Android asks for permission, the app explains
  what to allow and what to tap.
- **CLI and framework update**: the same check updates the prebuilt `ow`
  binary for the current system and architecture. The framework is bundled
  with `ow`, so it is updated at the same time. On Android the CLI and
  framework are bundled in the new APK.
- **Clear fallback**: when the network is down, GitHub is unreachable or the
  user has no permission, the Settings card shows the error and, when the
  update file was saved, the exact command or step to finish.
- **Exact package hints for missing tools**: `ow run`, `ow compile`,
  `ow check`, `ow info`, `ow doctor` and `ow languages` now detect the system
  at runtime (`/etc/os-release` for Linux Mint, Ubuntu, Debian, Fedora, Arch
  and Alpine, plus Termux, macOS and Windows) and show the exact command, for
  example `sudo apt install python3` on Linux Mint, `sudo dnf install
  python3` on Fedora, `sudo pacman -S python` on Arch, `sudo apk add python3`
  on Alpine, `pkg install python` on Termux, `brew install python` on macOS
  and `winget install --id Python.Python.3.12 -e` on Windows. The Launcher
  Settings language list and its browser preview use the same system-aware
  hints; the fixed `apt-get install ...` strings are gone.
- `docs/updates.md` documents the update flow, the permissions and the manual
  fallback for each system.

### Version and packaging for 0.0.3

- `ow`, the Go translator, the framework, the Launcher desktop app, and the
  Android Launcher use version 0.0.3; the Android Launcher uses versionCode 3.
- The Android APK uses the same release keystore, `minSdk 24`,
  `targetSdk 37`, and the bundled `ow` and translator libraries for all four
  ABIs.
- The winget and Scoop manifests point to version 0.0.3 and the direct
  `ow-windows-x64.exe` release asset.
- The release assets keep the same names with version 0.0.3:
  `openwork-launcher-0.0.3-universal-release.apk`,
  `openwork-launcher-0.0.3-aarch64-release.apk`, `ow-linux-x64`,
  `ow-windows-x64.exe`, `ow-macos-x64`, `ow-macos-arm64`,
  `ow-android-aarch64`, `OpenWork.Launcher_0.0.3_amd64.deb`,
  `OpenWork.Launcher_0.0.3_amd64.AppImage`,
  `OpenWork.Launcher_0.0.3_x64-setup.exe` and
  `OpenWork.Launcher_0.0.3_aarch64.dmg`. No zip is published.

## 0.0.2 - 2026-12-18

OpenWork 0.0.2 is the second public release. It ships the signed Android
Launcher APK for version 0.0.2 (versionCode 2), direct CLI binaries for every
supported platform, and the desktop packages.

### Fixes in 0.0.2

- `setup.sh` detects Termux from `HOME` (and the Termux prefix) even when
  `OW_PREFIX` is not set, so an Android phone downloads `ow-android-aarch64`
  instead of falling back to a source build. `arm64` is accepted as an alias
  of `aarch64`.
- `scripts/termux-install.sh` replaces an existing `ow` that does not run,
  even without `--update`, and refuses to stop on a broken binary. It also
  finds the temporary folder when `PREFIX` is unset.
- `ow` reads `kind` from `openwork.toml` only for a real `kind` key: comment
  lines such as `# kind = "gui"` and keys such as `kindness` no longer select
  the GUI kind. Inline comments after the value are accepted.
- The Launcher ignores files on `PATH` that are not executable on Unix, so a
  non-executable `ow` cannot hide a working installation.
- `scripts/check-repo-text.sh` reads the inline language matrices from
  `ci.yml`, skips the localized Launcher UI strings, and passes again. The
  broken links to the old language document name in `README.md` and
  `CHANGELOG.md` now point to `docs/language.md`.
- `markdownlint-cli2` now reports no errors and fails the Documents job when a
  document regresses. Long lines in the language table and the changelog are
  configured as allowed; bare URLs and fenced code blocks were fixed.
- The legacy raw-string allowlists are gone: the Rust allowlist shrank from
  171 lines to 0 (errors go through `user_error` or `user_error_message`,
  progress lines through `note`) and the Go allowlist from 25 lines to 0
  (through `userError`). The stale `go/raw_allowlist.txt` was removed.
- CI and the Release workflow use fewer macOS jobs (one consolidated CI macOS
  job and one macOS job that builds both x64 and arm64 CLI binaries), so
  GitHub no longer cancels queued macOS jobs. New automatic tests cover the
  setup and Termux installers, the Launcher executable check, and the project
  kind parser.

### Version and packaging for 0.0.2

- `ow`, the Go translator, the framework, the Launcher desktop app, and the
  Android Launcher use version 0.0.2; the Android Launcher uses versionCode 2.
- The Android APK keeps the same release keystore and signing configuration,
  `minSdk 24`, `targetSdk 37`, and the bundled `libow.so` and
  `libow_translate.so` for all four ABIs, aligned to 16 KB pages.
- The winget manifest points to version 0.0.2 and the direct
  `ow-windows-x64.exe` release asset.
- The release assets keep the same names with version 0.0.2:
  `openwork-launcher-0.0.2-universal-release.apk`,
  `openwork-launcher-0.0.2-aarch64-release.apk`, `ow-linux-x64`,
  `ow-windows-x64.exe`, `ow-macos-x64`, `ow-macos-arm64`,
  `ow-android-aarch64`, and the four desktop packages. No CLI zip is published.

## Unreleased (Flatpak, GUI and packages)

### Added

- Flatpak packaging and Flathub submission for OpenWork Launcher (`io.github.ciao22king.OpenWork`): manifest, AppStream metainfo, desktop entry, SVG icon, `flathub.json`, vendored Rust and npm sources, and `docs/flatpak.md`. The manifest builds from source on `org.gnome.Platform` 51 with the Rust and Node SDK extensions and installs `LICENSE`, `NOTICE` and `THIRD_PARTY_NOTICES.md`. Inside Flatpak the Launcher detects the sandbox from `/.flatpak-info` or `FLATPAK_ID`, runs `ow`, the language tools and the host package manager with `flatpak-spawn --host` (with a clear error when the `org.freedesktop.Flatpak` permission is missing), and never updates itself: the Launcher updates from Flathub, while the Settings Updates card still checks versions and updates `ow` and the framework. New workflow `.github/workflows/flatpak.yml` validates the metadata and builds the Flatpak.
- Rust GUI projects: `ow new <folder> --lang rust --kind gui` creates a Cargo project with a native `minifb` window, and `ow run` checks for a display on Unix and fails with a clear message when the machine is headless. `docs/gui.md` documents the toolkit, the headless message and the showcase.
- New showcase package `packages/rust-gui` (**OpenWork Atelier**): a native Rust GUI paint studio with the warm OpenWork palette, four color swatches, a **DABS** counter, a **CLEAR** button, a **SPRINKLE** button, mouse painting and keyboard shortcuts. It opens a real window on Linux, macOS and Windows and has unit tests plus a PNG `--screenshot` mode.
- `ow install` reads an optional `files` field in `package.toml`, downloads every listed file, and runs a `.rs` entry in a Cargo project with `cargo run --quiet`. The packages workflow validates the `files` list.
- New CI job `Rust GUI showcase`: runs `cargo fmt`, `cargo clippy` and `cargo test` on `packages/rust-gui`, opens the app under Xvfb, verifies the PNG screenshot, uploads it as an artifact, and checks `ow new --lang rust --kind gui` with the headless message and a real window under Xvfb.
- New `ow new <folder> --lang <language>` creates a small runnable project for one of the nineteen supported languages (python, javascript, typescript, ruby, perl, php, java, kotlin, csharp, swift, dart, go, c, cpp, rust, lua, r, elixir, shell): it prints a greeting, reads one argument and the project `data.txt` file. For C# it also creates `app.csproj`; for Rust it creates `Cargo.toml`; for Java it creates `Main.java` without a package. Unknown language: the list of valid values and exit 1. Existing folder that is not empty: clear error, nothing written. Added `docs/examples.md` with copy-paste examples.
- New `ow languages` command (with `--json`, `--wide`) that lists the nineteen supported languages, their extensions, startup file, the tool they need, whether it is installed, and how to install it; output in wide columns, in blocks, or with TAB depending on the terminal.
- `ow run --show-command` prints the working directory and the exact command on standard error.
- Messages about a missing tool name the exact command that is missing.
- `ow compile` prints the language it selected and the alternatives it ignored when the project holds more than one language.
- `ow info` prints the language recorded in the wrapper and the tool it needs, with status `found`/`missing`.
- `ow info` also prints the project folder the wrapper points to (`project dir`).
- The wrapper uses format 4: it adds `let project_dir` with the path relative to the wrapper folder; formats 2 and 3 are still read.
- Four languages added: TypeScript (compiled with `tsc`, run with `node`), Perl, Dart, and Kotlin (compiled with `kotlinc`/`java -jar`, or run with `kotlin`). Language order: Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua, Shell.
- Three languages added: Swift (run with `swift <file>`, ignores `Package.swift`), R (run with `Rscript --vanilla`), and Elixir (run with `elixir`; compiled `.ex` files are not supported). Language order: Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell.
- `ow compile` records the language and the startup file; the wrapper uses format 3, which adds the language and startup block to format 2. For Python it chooses `main.py`, then `__main__.py`, then the only `.py`; for JavaScript `main.js`, then `index.js`, then `app.js`, then the only `.js`; for Ruby `main.rb`, then `app.rb`, then the only `.rb`; for PHP `main.php`, then `index.php`, then the only `.php`; for Java `Main.java` with `public static void main`, then the only `.java` with `main`; for C# it requires a `.csproj` file; for Lua `main.lua`, then `init.lua`, then the only `.lua`; for Shell `main.sh`, then `run.sh`, then the only `.sh`; for Go `main.go` with `package main` (`go run .`) or the only `.go` (`go run <file>`); for C `main.c` or the only `.c`; for C++ `main.cpp`, `main.cc`, or `main.cxx`, or the only C++ source; for Rust `Cargo.toml` (`cargo run --quiet`) or the only `.rs` (`rustc`). When it cannot decide, it says so and does not compile. In a project with more than one runnable language, the fixed order decides: Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua, Shell, and the wrapper records the choice.
- `ow run project.ow` runs the Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua, or Shell project with its own interpreter or toolchain, compiling C, C++, and Rust first when needed, in the project folder, passing the arguments after `--`, connecting stdin/stdout/stderr, and returning the project exit code. `ow run --list project.ow` keeps the old listing. When the interpreter or compiler is missing, a clear message gives the install steps.
- String interpolation: inside a string, `${...}` is the value of the expression turned into text as `str()` does. A `$` not followed by `{` stays `$`; `\${` writes a literal `${`.
- `try { ... } catch name { ... }`: runs the first block and, when a runtime error occurs, runs the second with `name` bound to the error message (text). Syntax errors are not caught.
- Default parameter values: `fn name(a, b = 10) { ... }`. A parameter with a default cannot come before one without; the default is evaluated on every call and can use earlier parameters and outer variables.
- `contains(list, value)` and `index(list, value)`: search a list (equality by value, including nested lists). The names already worked on text; now they work on lists too.
- `read(path)`: reads a file as text; a clear error with the path and the reason when the file is missing or unreadable.
- `for x in list { ... }`: `for` also accepts a list; `x` is each element in order; an empty list runs the body zero times.
- `split(text, separator)`: returns a list of strings; without a separator it splits on whitespace; an empty separator is an error.
- `join(list, separator)`: joins a list into one string; values that are not strings use `str()`.
- Syntax errors now report a column, and `ow run` prints a caret under the wrong character.
- `--list` and `--time` can be used together.

### Fixed

- The declared minimum Rust version is now 1.75. The old value, 1.70, could not build the runner: `Stdio::from(Stderr)` needs Rust 1.74 and `File::set_modified` in the tests needs Rust 1.75. A CI job now builds and tests with the declared version, so the claim stays true.
- The library reports errors instead of panicking: `framework` no longer uses `unwrap`, `expect` or `panic!` in production code (`clippy::unwrap_used`, `clippy::expect_used` and `clippy::panic` are denied outside tests).
- `unsafe` is limited to the two FFI modules: both crates use `#![deny(unsafe_code)]`, and `framework/src/logic.rs` and `runner/src/translator.rs` are the only files that allow it.
- The wrapper no longer reads `${` in file and folder names as string interpolation: the translator and `ow compile` write `\${`, so a project in a folder named `café ${x}` works.
- Wrapper fields with non-ASCII text (`let project = "café"`) are read as UTF-8: before, every byte became a separate character and `ow run` could not find the project folder.
- A compile error no longer leaves the `.build.lock` file in the cache: before, the next `ow run` could wait up to 60 seconds. The lock is released when `cc`, `c++`, `rustc`, `go`, `tsc`, `javac`, `kotlinc`, or `dotnet` fail.
- The build cache is per user (`<temp>/openwork-<user>/...`). An error other than "lock already exists", such as a folder without write permission, now fails `ow run` at once with a clear message instead of waiting forever. A lock that stays held makes the run fail after 120 seconds.
- A single-file Rust build takes the build lock: two `ow run` calls no longer write the same binary.
- `for i in 0..N` with N larger than the execution limit gives an error (`range is too large`) instead of allocating a huge list and running out of memory.
- Swift: `Package.swift` is skipped by the scan, as the README says. A project with only `Package.swift` says clearly that it has no supported sources.
- Java: the class with `public static void main` is chosen even when the file declares a helper class before it.
- The R template and its test no longer print an empty last line: `cat(..., sep = "\n")` already writes the newline after the last line.
- The Swift exit-code test imports `Foundation`, so `exit(7)` works on Linux too.
- The R tests normalize line endings: on Windows R writes `\r\n`, so the suite stays green there too.
- The CI `swift` job uses `ubuntu-24.04` (the release the Swift package is built for) and installs `libncurses6` only when it is missing.
- The `compiles_with_force_flag_alone` test no longer uses `certificate.json` in the shared temporary folder: it no longer removes files of other processes and no longer fails when another test leaves a certificate there.
- Default parameter values are validated like any other expression. A bad call inside a default, such as `fn f(a = len())`, was accepted at compile time and then crashed the interpreter when the function was called without that argument; it is now a compile error.
- Source collection ignores symbolic links, so a link back to a parent folder can no longer make the scan run forever, and stops after 128 folder levels so a very deep tree cannot overflow the stack.
- `ow compile` writes the `.ow` file and its certificate under temporary names and then moves them into place. A failed write no longer deletes the old app: the old app and certificate stay as they were.
- A rebuild is decided from the contents of the inputs, not from file dates only. On a file system with one-second timestamps, an edit right after a build could keep the old binary; it cannot now.
- Build cache folders of a project that moved are removed on a later run, and the folder records its project path.
- The certificate is read as strict JSON: a duplicate key, an unknown escape such as `\q`, a wrong value type, a leading zero, or text after the object is an error with a clear message. `\u` escapes, including surrogate pairs, are decoded.
- An exit code above 255 or below 0, possible on Windows, is reported instead of being wrapped into one byte (`ow` then exits with 1).
- `ow run` prints a warning when it runs a sibling folder because the project folder in the wrapper is missing.

### Tests and coverage

- CI: the workflow is now twenty jobs. Each one has a job name that says what it checks, a `timeout-minutes`, a fixed action version, and minimal `permissions`; a new run on the same branch stops the older one. The final job `CI` depends on all the others and fails when one fails.
- CI: new jobs for the minimum Rust version, the documents, the workflows and scripts, security, coverage, the C core, the language matrix (one job per language), the end-to-end delivery scenario, and parallel runs with cache invalidation.
- CI: `cargo llvm-cov` and `go test -coverprofile` fail below 95% of the lines or statements and upload their reports.
- CI: the language jobs run `ow new`, `ow compile`, `ow run` with arguments, an app that exits with 7, a broken `.ow` file and a missing tool, each in its own job, so a broken language is visible in the job name.
- `doc_examples_compile_and_run` now reads `README.md`, `CHANGELOG.md` and every document in `docs/`, not only `docs/language.md`.
- `runner/tests/docs.rs` runs the README commands and compares the output that `docs/examples.md` promises.
- `c/tests/logic_test.c` tests the numeric core and runs under the address and undefined-behavior sanitizers in CI.
- CI: on Ubuntu the versions of Python, Node.js, Ruby, PHP, JDK, Go, C, C++, Rust, and Bash are printed before the tests.
- CI: a step fails when a language test is skipped on Ubuntu.
- CI: a smoke test runs a real project for every supported language and compares output and exit code.
- Automatic integration tests for Perl, TypeScript, Dart, and Kotlin in `runner/tests/new_languages.rs`: 31 tests (7 for Perl, 8 for TypeScript, 7 for Dart, 9 for Kotlin) that cover the normal case, arguments, a non-zero exit code, stdin, startup in a subfolder, a missing tool with a fake `PATH`, an ambiguous startup, a compile error (TypeScript and Kotlin), and two `.kt` files that use each other. They skip only when the tool is not available.
- Automatic integration tests for Swift, R, and Elixir in `runner/tests/new_languages.rs`: 22 tests (7 for Swift, 7 for R, 8 for Elixir) that cover the normal case, arguments, a non-zero exit code, stdin, startup in a subfolder, a missing tool with a fake `PATH`, an ambiguous startup, and for Elixir the `.ex`-only case (clear error). They skip only when the tool is not available.
- CI: the separate `sdks` job downloads and caches the Dart (3.14.3) and Kotlin (2.0.21) SDKs with `actions/cache`, then runs the real projects created by `ow new --lang dart` and `ow new --lang kotlin`, comparing the output.
- Tests for the new behavior: error columns, exit codes, atomic compile, content fingerprints, cache pruning, lock timeout, symlink loop, strict certificate JSON, and `--list` with `--time`.

### Fixed (older entries)

- Go: `ow run` builds with `go build` into a cache and then runs the binary; the exit code arrives without the `exit status N` line on standard error, and a rebuild happens only when a source or `go.mod` changed.
- Rust/Cargo: `ow run` checks the inputs before calling `cargo build`, so it does not print `building Rust project...` when nothing rebuilds.
- `ow compile`: when `-o` points to a folder with a `certificate.json` of another app, it stops with a message that names the file in conflict and suggests `--force` or another folder; with `--force` it overwrites and says so.
- The working directory is documented in the README: runnable projects use the project folder, while a `.ow` file run with `ow run file.ow` uses the current folder.
- A `.ow` wrapper can be moved together with its project folder: `ow run` finds the folder even when it was renamed, uses the startup file as a hint, and rebuilds the cache when the real project path changes. When the folder is deleted, `ow run` prints `project directory not found` and asks to compile again. Old wrappers with absolute paths keep working while the folder exists.

### Behavior changes

- `input(prompt)`: the prompt is written to standard error instead of standard output.

### Bugs fixed

- Recursion crash: nested function calls stop with an error after 384 calls, so the native stack cannot overflow.
- `-0` is no longer printed as `-0`.
- Error messages of `gcd`, `lcm`, `sqrt`, `pow`, and `clamp` are correct (invalid arguments, division by zero, domain).
- `ow compile ... --force` no longer replaces the certificate of another app in the same folder.
- `ow fmt file -w` writes the formatted file in the right place.
- `--help` of the subcommands (`run`, `check`, `verify`, `info`, `new`, `compile`, `fmt`) shows the usage.
- Arguments that are not UTF-8 are handled without a panic.
- A closed pipe (broken pipe) is handled without a panic.
- `sub` overflow is handled with an error instead of a panic.
- `repeat` with a huge count is refused above 10 MB.
- `ow-translate --help` and `-h` print the usage and exit with code 0; unknown options give `invalid option` instead of `stat <option>`.

### Tests and coverage (older entries)

- Runner tests for errors and edge cases (arithmetic, functions, lists, input, `open`, certificate).
- End-to-end tests in `scripts/test-cli.sh` that check exit codes and text.
- Go coverage of the translator raised from 89.1% to 98.9% of statements.
- Integration tests for the `ow-translate` binary (no arguments, `--help`, `-h`, `--version`, unknown option, missing directory, empty project, valid project).
- An FFI test that calls the real translator on a small project.
- CI compares `ow --version` and `ow-translate --version`.

### CI

- A real install step on Ubuntu and macOS: it runs the setup script in a temporary folder, then calls the installed binary with `--version` and `check` on an example.
- A CI step compares the versions of `ow` and `ow-translate`.
- Go and Rust tests run in CI on Linux, macOS, and Windows.

### Performance

- (no performance measurement in this cycle)

### Documentation

- README updated with the `ow-translate` command line, its flags, and the limits (384 nested calls, double-precision numbers, `%` with the sign of the first number).
- A single version is read from `go/cmd/ow-translate/VERSION`; `ow` and `ow-translate` print the same version.
- `setup.sh` and `setup.ps1` check the result of the `run` command.
- All documents, comments, CLI messages, and generated templates are in English.
