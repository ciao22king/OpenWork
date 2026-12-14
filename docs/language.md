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
- **Boolean**: `true` or `false`.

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

## Reading files

`read(path)` returns the contents of a file as text. On failure it raises a runtime error.

```ow
try {
  let t = read("data.txt")
  print t
} catch e {
  print "error: " + e
}
```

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
| `len(t)` | text | number of Unicode characters | argument is not text or a list |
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
| `len(list)` | list | number of elements | argument is not text or a list |
| `contains(list, v)` | list, value | `true` if the list contains `v` | first argument is not a list |
| `index(list, v)` | list, value | position of `v` in the list, `-1` when absent | first argument is not a list |
| `append(list, v)` | list, value | new list with `v` at the end | first argument is not a list |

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

### Running

| Name | Arguments | Returns | Error |
| --- | --- | --- | --- |
| `arg(i)` | number | command-line argument at index `i` | index out of range |
| `input()` / `input(prompt)` | optional prompt | one line from standard input | read error |
| `os()` | none | current operating system | never |
| `home()` | none | the user's home folder | never |
| `sep()` | none | the system path separator | never |
| `cwd()` | none | current working directory | never |
| `env(name)` | text | value of the environment variable, or empty text | argument is not text |
| `open(path)` | text | `true` if the system opened the file or folder | argument is not text |
| `read(path)` | text | file contents as text | file cannot be read |

## Exit codes

`ow run` returns 0 when the app ends normally, 1 when `ow` itself reports an
error, and the code the app returns otherwise. On Linux and macOS an app
stopped by a signal returns 128 plus the signal number, as a shell does:
`SIGTERM` gives 143, `SIGINT` gives 130. `ow` also prints the signal name on
standard error.
