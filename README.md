# OpenWork

OpenWork is a Rust framework and cross-platform runner for single-file `.ow`
console applications. Build the runner for macOS, Linux, or Windows; the same
UTF-8 `.ow` source runs on each platform.

## Workspace layout

- [`framework/`](framework): the `.ow` lexer, parser, validator, and runtime.
  The runtime gets its numeric logic from the C core.
- [`runner/`](runner): the `ow` command-line application. It owns process
  handling and starts the Go translator for `ow compile`.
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
cd go && go build -o ../target/release/ ./cmd/ow-translate
```

The runner is `target/release/ow` (Windows: `target/release/ow.exe`). To
cross-compile, install the desired Rust target and its platform linker, then
build the runner package for that target with Cargo.

`ow compile` needs the Go translator. The runner looks for `ow-translate` in
`OW_TRANSLATOR`, then next to the `ow` binary, then on `PATH`.

## Use the runner

```sh
ow new hello.ow
ow check hello.ow
ow check hello.ow arguments.ow
cat app.ow | ow run - -- first-argument
ow run hello.ow
ow run app.ow -- first-argument second-argument
printf 'Ada\n' | ow run examples/input.ow
ow compile ./my-project
ow compile ./my-project -o my-app.ow
ow compile ./my-project --force
```

`ow new` refuses to overwrite an existing file. Application arguments are
available to the program by zero-based index: `arg(0)` returns the first value.
`ow run -` reads the app from standard input. `ow check` accepts one or more
files and reports every failure.

`ow compile` creates one small `.ow` wrapper for a project. It finds `.py`,
`.rs`, `.go`, `.c`, `.cc`, `.cpp`, and `.cxx` files recursively, then writes
only the project name and the list of files. It does not copy, rewrite or
translate your code: the sources stay in their own files, so you keep coding
normally with your own language and tools. `ow run project.ow` prints the
project name and the file list; it does not execute the sources. The default
output is a sibling named after the project directory; use `-o` to choose
another `.ow` path. It never overwrites an existing output unless `--force` is given. Hidden files,
hidden directories, and `target`, `build`, `dist`, `vendor`, and
`node_modules` are skipped. Run `ow compile` again after you add or rename
source files. The runner validates the wrapper before it creates the output
file.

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
start..end { ... }`, and `fn name(params) { ... }` with `return`.
Lists use `[a, b]` and indexing `list[index]` (strings support indexing too).
Inside a loop, `break` leaves it and `continue` starts the next round.
Strings support `\"`, `\\`, `\n`, `\r`, and `\t`. Statements are separated
by a newline or `;`; `#` starts a comment.

Built-in functions:

| Function | Result |
| --- | --- |
| `arg(index)` | command-line argument at a zero-based index |
| `len(text)` | number of Unicode characters |
| `str(value)` | the value as text |
| `num(text)` | text as a number; fails when the text is not a number |
| `upper(text)`, `lower(text)` | text in upper or lower case |
| `trim(text)` | text without spaces at both ends |
| `contains(text, part)` | `true` when `text` contains `part` |
| `starts(text, prefix)`, `ends(text, suffix)` | `true` when the text starts or ends with the value |
| `replace(text, from, to)` | the text with every `from` changed to `to` |
| `index(text, part)` | position of `part` in `text` (0-based), or `-1` |
| `append(list, value)` | a new list with `value` added at the end |
| `repeat(text, count)` | `text` repeated `count` times |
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

`abs`, `min`, and `max` run in the C logic core. When a program fails, `ow`
prints the error and the source line it comes from.

`ow check` parses and validates variable references before execution. Runtime
errors include the source line. The default runtime also enforces a one-million
statement execution limit; Rust hosts can configure this limit. Blocks and
expression nesting are limited to 128 levels to keep parsing and execution
bounded.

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
