# The OpenWork language (`.ow`)

Reference guide. The code runs on macOS, Linux, and Windows with the same `ow` binary.

## Install and first program

Install Rust 1.70+ and Go 1.21+, then:

```sh
cargo build --release
```

The binary is `target/release/ow` (on Windows `target/release/ow.exe`). Try:

```ow
print "Hello, world!"
```

Run it with:

```sh
ow run hello.ow
```

## Variables

A variable belongs to the block where it is declared. `let` declares it, `set` updates it.

```ow
let limit = 3
let count = 0

while count < limit {
  print count
  set count = count + 1
}
```

## Types

- **Number**: double-precision floating point. Whole numbers above 9007199254740992 (2^53) lose precision.
- **Text**: a sequence of Unicode characters.
- **List**: a sequence of values in square brackets, for example `[1, 2, 3]`.
- **Map**: key/value pairs in curly braces, for example `{"name": "Ada", "age": 41}`. Keys are strings; values can be anything, including lists and other maps. Entries keep the order they were first added.
- **Boolean**: `true` or `false`.
- **Null**: `null`, the absence of a value. JSON data uses it, and it prints as `null`. It only equals itself: `null == 0` and `null == false` are both `false`.

```ow
let n = 42
let t = "hello"
let xs = [1, 2, 3]
let ok = true
print str(n) + " " + t + " " + str(len(xs)) + " " + str(ok)
```

## Operators

Arithmetic: `+`, `-`, `*`, `/`, `%`. Comparison: `<`, `<=`, `>`, `>=`, `==`, `!=`. Boolean: `and`, `or`, `not`.

`%` keeps the sign of the first number, as in C.

```ow
print 7 % 3
print -7 % 3
```

`+` on two texts joins them. `str(value)` turns a value into text.

A long chain of operators is fine: `1 + 1 + 1 + ...` with a thousand terms is
not nesting, and the nesting limit does not apply to it. Chains up to 4096
operators are accepted.

```ow
print 1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10
```

## String interpolation

Inside a string, `${...}` is the value of the expression, turned into text the same way `str()` does it.

```ow
let name = "Ada"
print "good morning ${name}, you have ${1 + 2} messages"
```

A `$` that is not followed by `{` stays a normal `$`. To write a literal `${`, use `\${`. A `}` without a `${` before it stays normal. An empty or invalid expression inside `${...}` is a syntax error with its line number.

## Statements

### if

```ow
let n = 5
if n > 3 {
  print "large"
} else {
  print "small"
}
```

### while

```ow
let i = 0
while i < 3 {
  print i
  set i = i + 1
}
```

### for over a range

```ow
for i in 0..5 {
  print i
}
```

### for over a list

```ow
let xs = [10, 20, 30]
for x in xs {
  print x
}
```

`for` also walks the characters of a text and the keys of a map, in the
order the keys were first added:

```ow
let person = {"name": "Ada", "age": 41}
for key in person {
  print key + ": " + str(person[key])
}
```

### break and continue

```ow
let i = 0
while i < 5 {
  set i = i + 1
  if i == 2 { continue }
  if i == 4 { break }
  print i
}
```

## Functions

Parameters are positional. You can give default values, at the end of the parameter list.

```ow
fn greet(name, title = "Mr.") {
  return title + " " + name
}
print greet("Rossi")
print greet("Bianchi", "Dr.")
```

Recursion is allowed. Nested calls stop after 384, to keep the native stack safe.

```ow
fn fib(n) {
  if n <= 1 { return n }
  return fib(n - 1) + fib(n - 2)
}
print fib(10)
```

## Modules

A program can be split over several `.ow` files. `import` at the top level
of a file brings another file in under a name, and its top-level variables
and functions are reached through that name:

```text
# lib/greet.ow
let visits = 0
fn hello(name) {
  set visits = visits + 1
  return "Hello, " + name + "!"
}

# main.ow
import "lib/greet.ow" as greet
print greet.hello("Ada")
print greet.visits
```

Without `as`, the name is the file name without `.ow`, so
`import "lib/greet.ow"` also gives you `greet.hello(...)`. Add `as name`
when the file name is not a usable identifier, or when two files would
collide.

The rules are deliberately small:

- Paths are relative to the file that imports, never to the folder you
  happen to run `ow` from, so a project folder can move as a whole. `../`
  is allowed. Absolute paths are refused, and the path must name a `.ow`
  file.
- Imports live at the top level of a file. Their order does not matter:
  a function can use an alias whose `import` line sits below it.
- Each module runs once, before the file that imports it, however many
  files import it. Importing the same file through different paths still
  runs it once. A cycle is an error that shows the chain.
- Names stay apart. A module sees its own top-level variables, its own
  imports and the built-ins, never the importer's variables or the locals
  of whoever called it. A function defined in a module can shadow a
  built-in inside that module only; from outside it is `greet.len(...)`.
- An alias cannot reuse a name the file already defines, or a built-in
  name: that is an error, never silent shadowing. A local variable with
  the same name inside a function does shadow the alias there.
- `greet` on its own is not a value, and functions are not values either:
  write `greet.hello("Ada")`, not `let f = greet.hello`.

`ow check main.ow` validates the whole graph: missing files, cycles,
syntax errors and names a module does not export are all reported with
the file and line they belong to, and so are runtime errors inside a
module. A program read from standard input (`ow run -`) resolves imports
against the current folder, since it has no folder of its own.

`ow compile` understands `.ow` projects too: a folder with `main.ow` (or
`app.ow`, or a single `.ow` file) plus its modules compiles to a wrapper
that lists every source file and runs the entry module. Compiling checks
the whole import graph first, so a broken module fails the compile instead
of surprising whoever receives the app. The entry, its modules and the
`assets/` folder are embedded in the wrapper, so the single file runs on
its own; `--no-embed` keeps the old reference-only wrapper. See
[single-file.md](single-file.md).

Files under `assets/` are the app's shipped data. `asset_text(name)`
returns one as text, `asset_bytes(name)` as a list of byte numbers, and
`assets()` lists the names, all relative to `assets/`. In development the
names read from the folder on disk; in a compiled single-file app they
come from inside the file, so the same code runs in both worlds.

There are limits against accidents: at most 256 modules, an import chain
at most 32 deep, and 16 MB of source in total.

See `examples/modules/` for a runnable three-file program:
`ow run examples/modules/main.ow`.

## The development loop: test, repl, watch

Three commands cover the edit-run cycle without leaving `ow`.

### `ow test`

Tests live in files named `*_test.ow`. Every top-level `fn test_name()`
with no arguments is a test; other functions are helpers. Test files can
import modules like any program, so the code under test stays in its own
file:

```ow
# math_test.ow
fn double(x) { return x * 2 }

fn test_double() {
  assert_eq(42, double(21))
  assert(double(0) == 0, "zero stays zero")
  assert_ne(double(1), double(2))
  assert_approx(0.3, 0.1 + 0.2, 0.001)
}
```

`ow test` searches the current folder recursively (hidden folders and
`target`, `build`, `dist`, `vendor`, `node_modules` are skipped);
`ow test <file|folder>...` runs only what you name. Files run in sorted
order, each isolated in a fresh runtime, and tests inside a file run in
definition order and share that file's top-level state. Printed output
is captured and shown for failures, or for every test with `--verbose`.
The summary counts passes and failures, the exit code is 0 or 1, and
`--json` prints the same report as JSON for scripts and CI. A test file
with no `test_*` functions is a failure, not a silent pass.

A failing assertion names the file and line; `assert_eq(expected,
actual)` shows both values. Assertions are ordinary built-ins, so they
also work in a program, and a call can stand alone as a statement
anywhere: `greet.hello("Ada")` discards the returned value.

Standard input is empty during tests: `input()` reads end of file and
returns `""` instead of blocking the suite. The usual execution and
call-depth limits apply per test.

For output that is easier to eyeball than to assert value by value,
`assert_snapshot(name, text)` compares text against
`__snapshots__/<test-file>-<name>.snap` next to the test file:

```ow
fn test_report() {
  assert_snapshot("report", "double 21 = 42\n")
}
```

A missing snapshot fails and says how to create it; a changed one fails
with a line diff (`-` is the snapshot, `+` is the new output).
`ow test -u` (or `--update-snapshots`) writes snapshots instead of
comparing them: check the written files before committing them, and
never pass `-u` in CI, so a missing or changed snapshot stays red
there. Snapshot comparison ignores line-ending differences.

### `ow repl`

`ow repl` is an interactive session. Expressions print their value
(strings quoted), statements run, and variables, functions and imports
persist between lines. Blocks can span lines: the prompt shows `...`
until the brackets close. Imports resolve against the current folder,
an imported module runs once, and redefining a variable or function
replaces it, which is how you fix a definition without restarting.
`:help` lists the commands, `:clear` forgets everything (including
loaded modules, so edited files reload), `:quit` and Ctrl-D exit, and
an error never ends the session. Ctrl-C stops the REPL.

Piped input runs the same way without prompts, which makes the REPL
usable in scripts: the exit code is 1 if any chunk failed.

```text
$ ow repl
OpenWork REPL - type code, :help for commands, :quit to exit
ow> let total = 40
ow> total + 2
42
ow> fn double(x) {
...   return x * 2
... }
ow> double(total)
80
```

### `ow run --watch`

`ow run --watch app.ow` runs the app, then reruns it whenever a file it
uses changes, until Ctrl-C. Each run is announced on standard error
with the time (UTC) and the exit code, and the changed files are named.
A syntax or runtime error is reported and watching continues: fix the
file and it runs again. `--watch` combines with `--time`,
`--show-command`, `--list` and app arguments after `--`.

What is watched depends on the target:

- a plain `.ow` file: the file and everything it imports, including a
  module that does not exist yet, so creating it reruns;
- a wrapper for an `.ow` project: the wrapper, the entry file and its
  modules;
- a wrapper for another language: the wrapper, the project's source
  files for that language and its manifests (`Cargo.toml`, `go.mod`,
  `package.json`, `requirements.txt`, and friends), so adding a source
  file also reruns;
- a project folder: its wrapper and every source file in it.

The watcher polls a few times a second and waits for saves to settle
before rerunning, so an editor's atomic save or a save-all is one
rerun, not several. It does not restart an app that is still running:
a long-running app finishes (or is stopped with Ctrl-C) before the next
run starts.

## Maps

Read a value with its key: `person["name"]`, or with a dot when the key
is a plain name: `person.name` means the same thing. A missing key is a runtime
error, like an out-of-range list index, and `try`/`catch` can catch it.
Maps are values, like lists: `put` and `remove` return a new map and leave
the original alone, the same way `append` works for lists.

```ow
let person = {"name": "Ada", "age": 41}
let older = put(person, "age", 42)
print person["age"]
print older["age"]
print keys(older)
print has(older, "name")
print merge({"a": 1, "b": 2}, {"b": 20, "c": 30})
```

Adding an existing key replaces its value and keeps its position. Two maps
are equal when they hold the same keys and values, in any order. A repeated
key in a literal keeps its first position and takes the last value.

## JSON

`json_parse(text)` turns JSON into values: objects become maps, arrays
become lists, and `null` becomes `null`. `json_stringify(value)` turns a
value back into JSON text; `json_stringify(value, true)` indents it with
two spaces.

```ow
let data = json_parse("{\"name\": \"Ada\", \"scores\": [10, 20], \"note\": null}")
print data["name"]
print data["scores"][1]
print data["note"]
print json_stringify(data)
print json_parse(json_stringify(data)) == data
```

Invalid JSON is a runtime error whose message gives the line and column
inside the JSON text. Input is limited to 10 MB and 128 levels of nesting.

## CSV

`csv_parse(text)` reads CSV (RFC 4180: quoted fields, doubled quotes,
newlines inside quotes, `\n` or `\r\n` rows) into a list of rows, each a
list of texts. With `{"headers": true}` the first row names the columns
and each later row becomes a map; a short row is padded with empty
texts, a long row is an error. `{"delimiter": ";"}` picks another
one-character delimiter (European spreadsheets, or `"\t"` for TSV).
Fields are always texts: turn numbers with `num()` when you need them.

`csv_stringify(rows)` writes CSV back, quoting fields that need it and
ending every row with a newline. Rows are lists of scalars (text,
numbers, booleans, `null` as an empty field) or maps: for maps the
first row's keys become the header line, a missing key is an empty
field and an unknown key is an error. The same `delimiter` option
applies.

```ow
let people = csv_parse("name;age\nAda;41\nBo;7\n", {"delimiter": ";", "headers": true})
print people[0]["name"]
print num(people[1]["age"]) + 1
print csv_stringify(people)
```

## try and catch

`try { ... } catch name { ... }` runs the first block. If a runtime error occurs, it runs the second block with `name` bound to the error message (a text). Syntax errors are not caught.

```ow
try {
  print read("missing.txt")
} catch e {
  print "could not read it: " + e
}
```

An error inside a function called from the `try` block is caught. An error inside the `catch` block stops the program.

## Input and output

`print` writes to standard output. `input()` and `input(prompt)` read one line from standard input; the prompt goes to standard error.

```ow
let line = input()
print "you wrote: " + line
```

## Reading and writing files

`read(path)` returns the contents of a file as text. `write(path, text)`
creates or replaces a file, and `append_text(path, text)` adds to the end
of it; both return the number of bytes written. The text is limited to
10 MB. Parent folders are not created for you: writing into a missing
folder is a runtime error, like reading a missing file.

```ow
try {
  let t = read("data.txt")
  print t
} catch e {
  print "error: " + e
}
```

So saving a result looks like `write("result.txt", json_stringify(data, true))`,
and reading it back is `json_parse(read("result.txt"))`.

## Errors and exit codes

`ow check file.ow` validates the code without running it. `ow run` runs it. On an error, `ow` prints the message with the source line, and the program exits with code 1.

```ow
try {
  let x = num("not a number")
  print x
} catch e {
  print "caught: " + e
}
```

## Built-ins

### Text

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `str(v)` | a value | the value as text | never |
| `num(t)` | text | the text as a number | text is not a number |
| `upper(t)` | text | text in upper case | argument is not text |
| `lower(t)` | text | text in lower case | argument is not text |
| `trim(t)` | text | text without leading and trailing spaces | argument is not text |
| `len(t)` | text | number of Unicode characters | argument is not text, a list, or a map |
| `contains(t, part)` | two texts | `true` if `t` contains `part` | second argument is not text |
| `starts(t, prefix)` | two texts | `true` if `t` starts with `prefix` | argument is not text |
| `ends(t, suffix)` | two texts | `true` if `t` ends with `suffix` | argument is not text |
| `replace(t, from, to)` | three texts | `t` with every `from` changed to `to` | argument is not text |
| `split(t)` / `split(t, sep)` | text, optional separator | list of parts; without a separator it splits on whitespace | empty separator |
| `join(list, sep)` | list, text | text built by joining the elements | first argument is not a list |
| `index(t, part)` | two texts | position of `part` in `t`, `-1` when absent | second argument is not text |
| `repeat(t, n)` | text, number | `t` repeated `n` times | `n` negative or not whole; result above 10 MB |
| `sub(t, start, length)` | text, two numbers | `length` characters of `t` from `start` | `start` or `length` negative or not whole; outside the text |

### Lists

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `len(list)` | list | number of elements | argument is not text, a list, or a map |
| `contains(list, v)` | list, value | `true` if the list contains `v` | first argument is not a list |
| `index(list, v)` | list, value | position of `v` in the list, `-1` when absent | first argument is not a list |
| `append(list, v)` | list, value | new list with `v` at the end | first argument is not a list |
| `sort(list)` | list of numbers or texts | new list in ascending order (stable; text order is by character code, so capitals come first) | mixed or other element types |
| `reverse(list)` | list | new list in reverse order | argument is not a list |

### Maps

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `len(map)` | map | number of entries | argument is not text, a list, or a map |
| `put(map, key, value)` | map, text, value | new map with `key` set to `value` | first argument is not a map, or key is not text |
| `remove(map, key)` | map, text | new map without `key` (unchanged if absent) | first argument is not a map, or key is not text |
| `keys(map)` | map | list of keys, in insertion order | argument is not a map |
| `values(map)` | map | list of values, in insertion order | argument is not a map |
| `has(map, key)` | map, text | `true` if the map has `key` | first argument is not a map, or key is not text |
| `contains(map, key)` | map, text | same as `has` | first argument is not a map, or key is not text |
| `merge(a, b)` | two maps | new map with both; on a shared key, `b` wins | argument is not a map |

### JSON

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `json_parse(text)` | text | the value the JSON describes | invalid JSON, input above 10 MB, nesting above 128 |
| `json_stringify(value)` / `json_stringify(value, pretty)` | value, optional boolean | JSON text; `pretty` indents with two spaces | second argument is not a boolean |

### CSV

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `csv_parse(text)` / `csv_parse(text, options)` | text, optional options map (`delimiter`, `headers`) | list of rows (lists of texts), or list of maps with `headers` | unclosed quote, text after a closing quote, bad delimiter, duplicate/empty header, row longer than the header, input above 10 MB |
| `csv_stringify(rows)` / `csv_stringify(rows, options)` | list of lists or list of maps, optional options map (`delimiter`) | CSV text, one newline-terminated row per line | mixed row kinds, non-scalar field, key the first map does not have, bad delimiter |

### Numbers

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `abs(n)` | number | absolute value | argument is not a number |
| `sqrt(n)` | number | square root | negative number |
| `pow(b, e)` | two numbers | `b` raised to `e` | argument is not a number |
| `clamp(v, min, max)` | three numbers | `v` limited to the range | `min` greater than `max` |
| `min(a, b)` | two numbers | the smaller one | argument is not a number |
| `max(a, b)` | two numbers | the larger one | argument is not a number |
| `gcd(a, b)` | two numbers | greatest common divisor | argument is not a number |
| `lcm(a, b)` | two numbers | least common multiple | argument is not a number |
| `random()` | none | a number from 0 (included) to 1 (excluded) | never |
| `random_int(min, max)` | two whole numbers | a whole number from `min` to `max`, both included | bounds not whole, or `min` above `max` |

`random` and `random_int` are seeded from the operating system and are
meant for games, shuffling, and sampling. They are not cryptographic:
never use them for tokens or passwords.

### Dates and times

Times are Unix epoch seconds (seconds since 1970-01-01 00:00:00 UTC) and
formatting is always UTC, so the same program prints the same text on
every machine.

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `now()` | none | current epoch seconds | never |
| `format_date(epoch)` | number | UTC date as `YYYY-MM-DD` (years 0000 to 9999) | epoch outside the supported range |
| `format_time(epoch)` | number | UTC time as `HH:MM:SS` | epoch outside the supported range |

```ow
print format_date(0)
print format_time(3661)
print format_date(1709164800)
```

### Testing

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `assert(cond)` / `assert(cond, message)` | boolean, optional text | `true` | condition is false, or not a boolean |
| `assert_eq(expected, actual)` / with message | two values, optional text | `true` | values differ; the error shows expected and actual |
| `assert_ne(a, b)` / with message | two values, optional text | `true` | values are equal |
| `assert_approx(expected, actual, epsilon)` / with message | three numbers, optional text | `true` | difference above `epsilon`, or `epsilon` negative |
| `assert_snapshot(name, text)` / with message | two texts, optional text | `true` | snapshot missing or different; only under `ow test` |

### Running

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `arg(i)` | number | positional command-line argument at index `i` | index out of range |
| `arg(name)` | text | declared argument value, typed (number, bool or text); see `[[args]]` in [data.md](data.md) | argument not declared for this app |
| `args()` | none | positional command-line arguments as a list of texts | never |
| `data_dir()` | none | the app's own data folder (`~/.openwork/data/<app>`), created on first use | host provided no data folder |
| `kv_get(key)` / `kv_get(key, default)` | text, optional value | stored JSON value, or the default (`null`) | store corrupt (a `.bak` copy is kept) |
| `kv_set(key, value)` | text, any JSON value | `true` | value not storable as JSON; store past 10 MB |
| `kv_delete(key)` | text | `true` if the key existed | store corrupt |
| `kv_keys()` / `kv_keys(prefix)` | optional text | keys in insertion order | store corrupt |
| `db_query(sql)` / `db_query(sql, params)` | text, optional list/map | rows as a list of maps with SQLite types | `sqlite3` tool missing; SQL error; more than 10,000 rows |
| `db_exec(sql)` / `db_exec(sql, params)` | text, optional list/map | map with `changes` and `last_insert_rowid`; one transaction, rolled back on error | `sqlite3` tool missing; SQL error; transaction-control statement |
| `input()` / `input(prompt)` | optional prompt | one line from standard input | read error |
| `os()` | none | current operating system (`windows`, `macos`, `linux`, `android`, or `web` in the [playground](playground.md)) | never |
| `home()` | none | the user's home folder | never |
| `sep()` | none | the system path separator | never |
| `cwd()` | none | current working directory | never |
| `env(name)` | text | value of the environment variable, or empty text | argument is not text, or not declared in `[permissions] env` |
| `secret(name)` | text | value of the app secret declared in `[permissions] secrets`, set with `ow secret set` | not declared, or not set for this app |
| `open(path)` | text | `true` if the system opened the file or folder | argument is not text |
| `notify(title, body)` | two texts | `true` if the desktop notification was shown | argument is not text, or `notify` not declared in `[permissions]`; a failed notification is `false`, never an error |
| `read(path)` | text | file contents as text | file cannot be read |
| `write(path, text)` | two texts | bytes written; creates or replaces the file | file cannot be written; text above 10 MB |
| `append_text(path, text)` | two texts | bytes written; adds to the end of the file | file cannot be written; text above 10 MB |
| `asset_text(name)` | text | the named `assets/` file as text | asset missing, name escapes `assets/`, or not UTF-8 |
| `asset_bytes(name)` | text | the named `assets/` file as a list of byte numbers | asset missing, or name escapes `assets/` |
| `assets()` | none | sorted list of asset names | never |
| `http_get(url)` / `http_get(url, options)` | text, optional options map | response map `{status, headers, body, url}`; see [http.md](http.md) | invalid URL; host not declared in `[permissions] net`; network failure or timeout |
| `http_post(url, body)` / with options | two texts, optional options map | response map, as `http_get` | as `http_get`; body above 10 MB |
| `http_request(method, url)` / with options | two texts, optional options map | response map, as `http_get` | as `http_get`; invalid method |

The HTTP built-ins follow redirects (re-checking the `net`
permission at every hop), return non-200 statuses instead of
raising, and read the whole body as text, up to 10 MB. Options,
redirect rules, the `net` patterns and the `https://`-through-curl
design are in [http.md](http.md). In the web
[playground](playground.md) they are a clear error, like the file
and data built-ins, and `os()` returns `web` and `now()` returns
`0`.

## Exit codes

`ow run` returns 0 when the app ends normally, 1 when `ow` itself reports an
error, and the code the app returns otherwise. `ow test` returns 0 when
every test passes and 1 otherwise. On Linux and macOS an app
stopped by a signal returns 128 plus the signal number, as a shell does:
`SIGTERM` gives 143, `SIGINT` gives 130. `ow` also prints the signal name on
standard error.
