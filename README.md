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
ow check hello.ow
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
```

`ow new` refuses to overwrite an existing file. Application arguments are
available to the program by zero-based index: `arg(0)` returns the first value.
`ow run -` reads the app from standard input. `ow check` accepts one or more
files and reports every failure. `ow run --time app.ow` prints the run time in
milliseconds on standard error. `ow fmt app.ow` prints the app with two-space
indentation; `ow fmt -w app.ow` writes the file in place and keeps its line
endings.

`ow compile` creates one small `.ow` wrapper for a project. It finds `.py`,
`.rs`, `.go`, `.c`, `.cc`, `.cpp`, and `.cxx` files recursively, then writes
only the project name and the list of files. It does not copy, rewrite or
translate your code: the sources stay in their own files, so you keep coding
normally with your own language and tools. `ow run project.ow` prints the
project name and the file list; it does not execute the sources. The default
output is a sibling named after the project directory; use `-o` to choose
another `.ow` path. It never overwrites an existing output unless `--force` is given. Hidden files,
hidden directories, and `target`, `build`, `dist`, `vendor`, and
`node_modules` are skipped. Symbolic links inside a project are not followed,
so a link cannot pull a source from outside the project. Run `ow compile` again
after you add or rename source files. The runner validates the wrapper before
it creates the output file.

### Certificate

`ow compile` also writes `certificate.json` next to the `.ow` file. Like the
`Info.plist` of a macOS application, it describes the app: the file name, the
project name, the size in bytes, the SHA-256 digest, the creation time in UTC,
and the version of `ow` that built it. A signature covers those fields. The
layout is at format version 2.

`ow verify app.ow` reads the `.ow` file and its `certificate.json`, then
reports `OK` when both still match. It accepts more than one file, like
`ow check`. It fails with a clear message when a byte of the `.ow` file
changed, when the certificate itself was edited, when the format is not
supported, or when a certificate field is missing or invalid. A renamed `.ow` file no
longer matches its certificate: run `ow compile` again.

`ow info app.ow` prints the fields of the certificate, then says if the app
still matches. Use it to read the digest and the build time of an app, even
when the app changed.

`ow run app.ow` prints a warning on standard error when its `certificate.json`
no longer matches the app. It still runs the app; use `ow verify` when you want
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

```text
# Variables are block-scoped. `let` declares; `set` updates.
let limit = 3
let count = 0

while count < limit {
  print "iteration " + str(count)
  set count = count + 1
}

if count == limit and not false {
  print "done"
} else {
  print "not done"
}
```

The runtime supports strings, numbers, booleans, variables, `print`,
arithmetic (`+`, `-`, `*`, `/`, `%`), comparisons, equality, boolean operators
(`and`, `or`, `not` or `!`), `if`/`else` (including `else if` chains), `while`, `for name in
start..end { ... }` or `for name in list { ... }`, and `fn name(params) { ... }` with `return`.

Function parameters may have default values: `fn greet(name, greeting = "hi") { ... }`. A parameter with a default cannot come before one without. The default is evaluated on every call and may use earlier parameters and outer variables.

`try { ... } catch name { ... }` runs the first block and, if a runtime error happens, runs the second with `name` bound to the error message (a string). Syntax errors are not caught.

```ow
try {
  print read("missing.txt")
} catch e {
  print "could not read the file: " + e
}
```
Lists use `[a, b]` and indexing `list[index]` (strings support indexing too).
Inside a loop, `break` leaves it and `continue` starts the next round.
Strings support `\"`, `\\`, `\n`, `\r`, and `\t`. Statements are separated
by a newline or `;`; `#` starts a comment.
Numbers are double precision: whole numbers above 9007199254740992 (2^53)
lose precision. `%` keeps the sign of the left number, like C.

Built-in functions:

| Function | Result |
| --- | --- |
| `arg(index)` | command-line argument at a zero-based index |
| `len(text)` | number of Unicode characters |
| `str(value)` | the value as text |
| `num(text)` | text as a number; fails when the text is not a number |
| `upper(text)`, `lower(text)` | text in upper or lower case |
| `trim(text)` | text without spaces at both ends |
| `contains(text, part)` / `contains(list, value)` | `true` when `text` contains `part`, or `list` contains `value` |
| `starts(text, prefix)`, `ends(text, suffix)` | `true` when the text starts or ends with the value |
| `replace(text, from, to)` | the text with every `from` changed to `to` |
| `split(text, separator)` | list of parts; with no separator, splits on whitespace |
| `join(list, separator)` | text made by joining the elements with `separator` |
| `index(text, part)` / `index(list, value)` | position of `part` in `text`, or of `value` in `list`; `-1` if not found |
| `append(list, value)` | a new list with `value` added at the end |
| `repeat(text, count)` | `text` repeated `count` times; stops with an error above 10 MB |
| `sub(text, start, length)` | `length` characters of `text` from `start` |
| `abs(number)` | absolute value |
| `sqrt(number)` | square root |
| `pow(base, exponent)` | base raised to exponent |
| `clamp(value, min, max)` | value limited to the range |
| `min(a, b)`, `max(a, b)` | smaller or larger number |
| `gcd(a, b)`, `lcm(a, b)` | greatest common divisor / least common multiple |
| `input()`, `input(prompt)` | one line from standard input, with an optional prompt |
| `os()` | current operating system: `windows`, `macos`, `linux`, or `unknown` |
| `home()` | the current user's home directory |
| `sep()` | the path separator for the current operating system |
| `cwd()` | the current working directory |
| `env(name)` | the value of an environment variable, or empty text |
| `open(path)` | open a file or folder with the system default handler; `true` on success |
| `read(path)` | contents of a file as text; error when the file cannot be read |

`abs`, `min`, and `max` run in the C logic core. When a program fails, `ow`
prints the error and the source line it comes from.

`ow check` parses and validates variable references before execution. Runtime
errors include the source line. The default runtime also enforces a one-million
statement execution limit; Rust hosts can configure this limit. Blocks and
expression nesting are limited to 128 levels to keep parsing and execution
bounded. Nested function calls stop with an error after 384 calls, so a deep
recursion cannot overflow the native stack. On a 1 MB stack, the Windows
default, a release build handled 500 calls, so the limit keeps a margin.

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
