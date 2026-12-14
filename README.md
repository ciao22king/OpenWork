# OpenWork

OpenWork is a Rust framework and cross-platform runner for single-file `.ow`
console applications. Build the runner for macOS, Linux, or Windows; the same
UTF-8 `.ow` source runs on each platform.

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

## Build and test

Install Rust 1.70 or newer and Go 1.21 or newer. The framework compiles the C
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

## CI

Every push and every pull request runs the workflow in
[.github/workflows/ci.yml](.github/workflows/ci.yml). Each job has a name that
says what it checks:

- `rust static`: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo doc`
  with warnings as errors, and no `unwrap`, `expect` or `panic` in the library
  crates.
- `msrv`: build and test with Rust 1.70, the oldest supported version. This
  job checks that the crates and the README name the same version.
- `test` (Ubuntu, Windows): `cargo test --workspace --all-features`, the
  release build, every command end to end, the Go race tests and the sample
  project. A skipped test fails the job on Ubuntu. On Ubuntu one step runs
  `ow doctor --allow-missing` and never fails the job.
- `macOS`: the macOS checks that are not per language: the Rust tests, the
  release build with its artifact, and `setup.sh`.
- `macOS languages (<list>)`: three jobs, each running four languages through
  the reusable workflow [.github/workflows/language.yml](.github/workflows/language.yml).
  A public repository gets only a few macOS runners at the same time, and a job
  per language waited in the queue until GitHub cancelled it, so each job
  covers a small group and its name lists the languages it runs. The three jobs
  run one after another (`needs`), because the macOS runners arrive one at a
  time and a job that waits more than fifteen minutes for a runner is
  cancelled; a red group still lets the next group report, and the log groups
  say which language failed.
- `test, one thread`: the same tests with `--test-threads=1`, and the tests
  that share a project folder three times in a row.
- `coverage`: `cargo llvm-cov` for Rust and `go test -coverprofile` for Go.
  The job fails under the gate and uploads the report as an artifact. The Go
  measurement uses `-coverpkg=./...`, so the translator behind
  `cmd/ow-translate` counts too, and its unit tests call the internal functions
  directly. The gate is in the `RUST_MIN_COVERAGE` (76.0) and
  `GO_MIN_COVERAGE` (88.0) variables at the top of the workflow; raise them
  when the numbers rise.
- `go`: `gofmt -l`, `go vet`, `go build`, `go test -race` and `govulncheck`.
- `c core`: the C core with `-Wall -Wextra -Werror -pedantic` on GCC and
  Clang, and its tests under AddressSanitizer and UndefinedBehaviorSanitizer.
- `lang <language>`: one job for each of the sixteen languages that need no
  large download. Each job creates a project with `ow new`, compiles it, runs
  it with arguments, checks the exit code, a broken source and a second run
  from the cache. `sdks` runs Dart and Kotlin, `swift` runs Swift on Linux.
- `end to end`: projects in folders with spaces, accents and special
  characters, a move, a cache hit, a rebuild, a deleted cache and the exit
  codes.
- `docs`: every `ow` example in `README.md`, `docs/*.md` and `CHANGELOG.md`
  compiles and runs, the command sessions in `docs/examples.md` run, no Italian
  word is left in the tracked files, and every language in the README table
  has a job.
- `scripts and workflow files`: `shellcheck`, `actionlint`, `yamllint` and the
  PowerShell parser on `setup.ps1`.
- `security`: `cargo deny check`, `cargo audit` and `gitleaks`.
- `release build` (Ubuntu, Windows): a release build with its artifacts, and a
  run of the built binary. This verifies the release build; it publishes
  nothing. The macOS binary comes from the `macOS` job.
- `setup` (Ubuntu, Windows): `setup.sh`, `setup.ps1` and the `curl` install.
  The `macOS` job runs `setup.sh` too.

Two steps report a problem without failing the build, and both say why in the
workflow: `cargo audit` (the advisory database is a network service, and
`cargo deny` checks the same advisories as a blocking step) and the
PowerShell parse of `setup.ps1` when `pwsh` is not on the runner (the Windows
`setup` job runs `setup.ps1` for real).

Read the state from the single job **`CI status`**: it depends on every other
job and fails when one of them fails. Every action is pinned to a commit, each
job has a time limit, and a new push cancels the run that is still going.

Run the same checks on your machine:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
sh scripts/test-cli.sh target/debug/ow
sh scripts/test-language.sh python target/debug/ow
sh scripts/test-e2e.sh target/debug/ow
sh scripts/test-cache.sh target/debug/ow
sh scripts/test-c-core.sh
sh scripts/check-docs.sh target/debug/ow
sh scripts/check-repo-text.sh target/debug/ow
sh scripts/bench.sh target/release/ow c 10
```

## Check the environment

`ow doctor` checks the tool of every supported language and prints one line for
each, with the version it found or the command that installs it:

```text
python       ok        Python 3.12.3                  (python3)
javascript   ok        v24.22.1                       (node)
ruby         missing   install: brew install ruby | apt-get install ruby
go           ok        go version go1.27.5 linux/amd64 (go)
rust         ok        rustc 1.100.1 (20ddd0171 2026-11-25) (rustc (cargo))

17 of 19 tools found. Missing: ruby, kotlin
```

The command exits 1 when a tool is missing, so a script can stop early:
`ow doctor --allow-missing` reports without failing. `--lang <language>` checks
one language, and `--json` prints the same report as JSON for a script. Colour
appears only on a terminal; a pipe gets plain text.

## Performance

`ow run` reads the wrapper, checks the cache and starts the app. When the cache
is warm it starts one process: the app itself. When the cache is cold, a
compiled language adds one compiler call.

These numbers come from `sh scripts/bench.sh target/release/ow <language> 10`
on Linux, release build, same machine:

| Case | Median | Mean |
| --- | --- | --- |
| C project, cache warm | 0 ms | 0.0 ms |
| C project, cache cold | 23 ms | 23.1 ms |
| Python project, cache warm | 13 ms | 14.4 ms |
| Python project, cache cold | 13 ms | 13.2 ms |

A warm C run took 1 ms and a cold one 24 ms before the runner stopped starting
an extra process on a cached run. Measure your own machine:

```sh
sh scripts/bench.sh target/release/ow python 10
```

## Troubleshooting

- `ow: the `python3` command is missing. Install it with: ...` — the tool for
  that language is not on the `PATH`. Install it, then run `ow languages` to
  see every tool and its status.
- `ow: project directory not found: ...` — the `.ow` wrapper points to a folder
  that moved or was deleted. Run `ow compile` again in the project folder.
- `ow: could not find the main class in ...` — a Java file without a static
  `main` method. Add `public static void main(String[] args)` or
  `static void main(String[] args)`, or name the entry file `Main.java`.
- `ow: cannot determine the startup file: ...` — the folder holds several
  possible entry files. Name the one to use `main.<ext>` (`Main.java`,
  `Main.kt`, `main.go`, `main.cs`), or keep a single source file.
- `ow: timed out after 120000 ms waiting for the build lock ...` — another
  build holds the lock, or a killed build left the file. Wait, or remove the
  `.build.lock` file named in the message.
- `ow: the app was stopped by SIGTERM (signal 15); reporting 128 + 15 = 143` —
  the app was killed by a signal; the exit code is the one a shell reports.

## Install

`setup.sh` (Linux, macOS) and `setup.ps1` (Windows) check Rust, Go, and a C
compiler, build the release runner, run a smoke test, and install `ow` for the
current user.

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
folder, and `OW_REF` to pick a branch when the script downloads the source.

## Use the runner

```sh
ow new hello.ow
ow new my-project --lang python
ow check hello.ow
ow clean --dry-run
ow doctor
ow check hello.ow arguments.ow
cat app.ow | ow run - -- first-argument
ow run hello.ow
ow run --time hello.ow
ow run app.ow -- first-argument second-argument
ow fmt app.ow
ow fmt -w app.ow
printf 'Ada\n' | ow run examples/input.ow
ow compile ./my-project
ow compile ./my-project -o my-app.ow
ow compile ./my-project --force
ow verify my-app.ow
ow info my-app.ow
ow languages
ow languages --json
```

`ow new --lang <language>` creates a small runnable project for one of the nineteen supported languages: python, javascript, typescript, ruby, perl, php, java, kotlin, csharp, swift, dart, go, c, cpp, rust, lua, r, elixir, shell. See [docs/examples.md](docs/examples.md) for copy-paste examples.

`ow new` refuses to overwrite an existing file. Application arguments are
available to the program by zero-based index: `arg(0)` returns the first value.
`ow run -` reads the app from standard input. `ow check` accepts one or more
files and reports every failure. `ow run --time app.ow` prints the run time in
milliseconds on standard error. A syntax error shows its line, its column, and
a caret under the wrong character. `ow fmt app.ow` prints the app with two-space
indentation; `ow fmt -w app.ow` writes the file in place and keeps its line
endings.

`ow compile` creates one small `.ow` wrapper for a project. It finds the source
files of every supported language (`.py`, `.js`, `.ts`, `.rb`, `.pl`, `.php`,
`.java`, `.kt`, `.cs`, `.swift`, `.dart`, `.go`, `.c`, `.cc`, `.cpp`, `.cxx`,
`.rs`, `.lua`, `.R`, `.r`, `.exs`, `.sh`) recursively, then writes the project
name, its language, the startup file, and the list of files. It does not copy,
rewrite or translate your code: the sources stay in their own files, so you keep
coding normally with your own language and tools. For a
Python project it chooses `main.py`, then `__main__.py`, then the only `.py`
file; for JavaScript it chooses `main.js`, then `index.js`, then `app.js`, then
the only `.js` file; for Ruby it chooses `main.rb`, then `app.rb`, then the
only `.rb` file; for PHP it chooses `main.php`, then `index.php`, then the
only `.php` file; for Java it chooses `Main.java` with `public static void main`, then the only `.java` with `public static void main`; for C# it requires a `.csproj` file; for Lua it chooses `main.lua`, then `init.lua`, then the only `.lua` file; for Shell it chooses `main.sh`, then `run.sh`, then the only `.sh` file; for Go it uses `main.go` with `package main` (run with
`go run .`), or the only `.go` file (run with `go run <file>`); for C it
uses `main.c`, or the only `.c` file; for C++ it uses `main.cpp`, `main.cc`,
or `main.cxx`, or the only C++ source; for Rust it uses `Cargo.toml` with
`cargo run --quiet`, or the only `.rs` file compiled with `rustc`. If it cannot
choose, `ow compile` reports the problem instead of guessing. A project that
contains more than one runnable language picks one with the fixed order Python,
JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C,
C++, Rust, Lua, R, Elixir, Shell, and the wrapper records which language it
picked.
`ow run project.ow` compiles C, C++ and Rust first when needed and runs the
result in the project folder, passing the arguments after `--`, and returns the
project's exit code. The project folder is the working directory for runnable
projects. A plain `.ow` file run with `ow run file.ow` uses the current working
directory instead, so use `cd` into the project folder before running it when
relative paths are involved. `ow run --list project.ow` keeps the old behaviour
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
Python | `main.py`, `__main__.py`, or the only `.py` file | Python 3 | yes
JavaScript | `main.js`, `index.js`, `app.js`, or the only `.js` file | Node.js (`brew install node` or https://nodejs.org/) | yes
TypeScript | `main.ts`, `index.ts`, `app.ts`, or the only `.ts` file | Node.js + tsc (`npm install -g typescript`) | yes
Ruby | `main.rb`, `app.rb`, or the only `.rb` file | Ruby (`brew install ruby`, `apt-get install ruby`, https://www.ruby-lang.org/) | yes
Perl | `main.pl`, `app.pl`, or the only `.pl` file | Perl (`apt-get install perl`, `brew install perl`, https://www.perl.org/) | yes
PHP | `main.php`, `index.php`, or the only `.php` file | PHP (`brew install php`, `apt-get install php-cli`, https://www.php.net/downloads) | yes
Java | `Main.java` with `public static void main`, or the only `.java` with `main` | JDK (`brew install openjdk`, `apt-get install default-jdk`, https://adoptium.net/) | yes
Kotlin | `Main.kt`, `main.kt`, or the only `.kt` file | Kotlin (`brew install kotlin`, SDKMAN, https://kotlinlang.org/docs/command-line.html) | yes (separate job)
C# | a `.csproj` file (required) | .NET SDK (`brew install dotnet`, `apt-get install dotnet-sdk-8.0`, https://dotnet.microsoft.com/download) | yes
Swift | `main.swift`, or the only `.swift` file | Swift (Xcode Command Line Tools on macOS, https://swift.org/install/ on Linux) | yes (macOS, separate Linux job)
Dart | `main.dart`, `bin/main.dart`, or the only `.dart` file | Dart (https://dart.dev/get-dart) | yes (separate job)
Go | `main.go` with `package main`, or the only `.go` file | Go (`https://go.dev/dl/`) | yes
C | `main.c`, or the only `.c` file | a C compiler (`cc`, or `CC`) | yes
C++ | `main.cpp`, `main.cc`, `main.cxx`, or the only C++ source | a C++ compiler (`c++`, or `CXX`) | yes
Rust | `Cargo.toml`, or the only `.rs` file | Rust (`rustup`, https://rustup.rs/) | yes
Lua | `main.lua`, `init.lua`, or the only `.lua` file | Lua (`brew install lua`, `apt-get install lua5.4`, https://www.lua.org/) | yes
R | `main.R`, `app.R`, or the only `.R`/`.r` file | R (`apt-get install r-base`, `brew install r`, https://cran.r-project.org/) | yes
Elixir | `main.exs`, `app.exs`, or the only `.exs` file | Elixir (`apt-get install elixir`, `brew install elixir`, https://elixir-lang.org/install.html) | yes
Shell | `main.sh`, `run.sh`, or the only `.sh` file | Bash (usually already installed) | yes

Swift packages (`Package.swift`) are not supported: OpenWork runs a single
`.swift` file with `swift <file>` and `ow compile` ignores the package manifest.
Elixir projects must use an `.exs` script; `ow compile` refuses a project with
only compiled `.ex` files and says so.

The fixed language order is Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell. The CI runs a small real project for every supported language: Swift runs on macOS and in its own Linux job, and Dart and Kotlin run in the separate `sdks` job. C, C++ and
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

## `.ow` language

The complete reference is in [docs/language.md](docs/language.md): variables, types, operators, statements, functions, `try`/`catch`, input/output, files, errors, and every built-in.

A taste:

```ow
let xs = [1, 2, 3]
for x in xs { print x }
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
# Ok::<(), Box<dyn std::error::Error>>(())
```

A Rust host can give `input()` its own reader with
`Runtime::with_input(Box::new(reader))`; `execute` takes `&mut self`.

The current runtime focuses on portable console apps. Native GUI toolkits,
networking, filesystem APIs, and sandboxing are not included.

## Delivering a project

To give a project to another person, send these two things together:

- the project folder, with its sources and project files;
- the `.ow` file created by `ow compile`.

You do not need to send the cache: `ow` rebuilds it in the temporary folder
(`<temp>/openwork/<user>/<hash>`). The hash depends on the real path of the
project, so the first run after a move rebuilds and says so.

The person who receives the project needs the language tools (compiler or
interpreter) that `ow info` names. `ow info app.ow` also prints the project
folder the wrapper points to, the language, and the tool it needs.

If the wrapper is moved alone or the project folder is deleted, `ow run` prints
a clear message and asks you to compile again. Wrappers with absolute project
paths keep working while the folder still exists.

## Portable bundles (GitHub Actions)

The release workflow (`.github/workflows/release.yml`) builds `ow` and
`ow-translate` for Linux, Windows, and macOS, compiles `sample/` into
`sample.ow`, and packages each platform as a zip/tarball containing the
binary, the `.ow` file, the sources, and a double-click launcher
(`run-sample.bat`, `run-sample.command`, or `run-sample.sh`). Extract the
archive and run the launcher to open the app without installing the CLI.

On Windows you can also register `.ow` files with the bundled runner by
running `register-ow-windows.bat` as Administrator; after that, double-clicking
any `.ow` file opens it with `ow run`.

## Single binary

The Go translator is now linked into the `ow` binary as a static C library
(built automatically by `runner/build.rs` via `go build -buildmode=c-archive`).
`ow compile` no longer needs a separate `ow-translate` executable.

## Translator command line

`ow-translate <directory>` scans a project directory for supported source files
(`.py`, `.rs`, `.go`, `.c`, `.cc`, `.cpp`, `.cxx`) and prints the generated
OpenWork wrapper to stdout.

```
ow-translate --help      show usage and exit 0
ow-translate --version   print the version and exit 0
```

An unknown option (anything starting with `-` that is not listed above) is
rejected with an `invalid option` message and exit code 1.
