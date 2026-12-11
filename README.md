# OpenWork

OpenWork is a Rust framework and cross-platform runner for single-file `.ow`
console applications. Build the runner for macOS, Linux, or Windows; the same
UTF-8 `.ow` source runs on each platform.

## Workspace layout

- [`framework/`](framework): lexer, parser, validator, runtime, and Rust API.
- [`runner/`](runner): the `ow` command-line application.
- [`examples/`](examples): runnable `.ow` programs.

## Build and test

Install Rust 1.70 or newer, then:

```sh
cargo test
cargo build --release
```

The runner is `target/release/ow` (Windows: `target/release/ow.exe`). To
cross-compile, install the desired Rust target and its platform linker, then
build the runner package for that target with Cargo.

## Use the runner

```sh
ow new hello.ow
ow check hello.ow
ow run hello.ow
ow run app.ow -- first-argument second-argument
ow compile ./my-project
ow compile ./my-project -o my-app.ow
```

`ow new` refuses to overwrite an existing file. Application arguments are
available to the program by zero-based index: `arg(0)` returns the first value.

`ow compile` finds `.py`, `.rs`, `.go`, `.c`, `.cc`, `.cpp`, and `.cxx` files
recursively and translates the supported console-program subset into one
validated `.ow` file. The default output is a sibling named after the project
directory; use `-o` to choose another `.ow` path. It never overwrites an
existing output. This is a limited source translator, not a complete
implementation of those languages: imports/includes are skipped, and
unsupported syntax or external-library behavior is rejected or unavailable.
The supported subset includes simple variable assignments, arithmetic,
`print`/`println`/`printf`-style single-value output, `if`, and `while`
(Go's condition-only `for` is translated to `while`). Translated programs are
validated before the output file is created.

Try the included example with `ow run examples/hello.ow`.
The [`arguments.ow`](examples/arguments.ow) example demonstrates passing
arguments to an app.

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
(`and`, `or`, `not` or `!`), `if`/`else`, and `while`. Strings support `\"`,
`\\`, `\n`, `\r`, and `\t`. `len(string)` counts Unicode characters, `str(value)`
converts a value to text, and `arg(index)` reads command-line arguments.
Statements are separated by a newline or `;`; `#` starts a comment.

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

The current runtime focuses on portable console apps. Native GUI toolkits,
networking, filesystem APIs, and sandboxing are not included.
