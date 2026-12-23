# OWToO: translate other languages to `.ow`

OWToO is released in stages. Each stage translates a **declared subset**
of more languages into readable `.ow` source:

| Stage | Languages |
| --- | --- |
| First | Python (`.py`), JavaScript (`.js`, `.mjs`), Go (`.go`) |
| Second | Ruby (`.rb`), Lua (`.lua`), PHP (`.php`) |
| Third | Java (`.java`), C# (`.cs`), TypeScript (`.ts`, `.mts`), Rust (`.rs`) |
| Fourth | Perl (`.pl`), Kotlin (`.kt`), Swift (`.swift`), Dart (`.dart`), C (`.c`, `.h`), C++ (`.cpp`, `.cc`, `.cxx`, `.hpp`), R (`.r`), Elixir (`.ex`, `.exs`), Shell (`.sh`) |

```sh
ow translate app.py -o app.ow
ow translate Main.java --json
ow translate Program.cs --allow-partial
ow translate main.rs -o main.ow
ow translate app.pl -o app.ow
ow translate Main.kt --json
ow translate main.c --allow-partial
ow translate run.sh -o run.ow
```

## Supported subset

The subset is line-oriented on purpose: **one statement per line**, no
objects, no exceptions, no async, no closures, no generics. Across all
nineteen languages it covers:

- Variables and assignment (`let`/`var`/`const`/`local`/`val`/`final`/
  `my`/`auto`, `:=`, typed declarations such as `int total = 0;`,
  Rust `let mut`, TypeScript/Kotlin/Swift annotations dropped),
  augmented assignment where the language has one, `x++`/`x--` where
  the language has them (not Kotlin/Swift/R/Elixir/Shell)
- Print forms (`print`, `console.log`, `fmt.Println`, `puts`, `echo`,
  `System.out.println`, `Console.WriteLine`, `println!` with `{}`
  placeholders, C# `$"..."` and JS/TS template literals, Perl
  `say`/`print "...\n"`, Kotlin `println`, Swift/Dart `print`, C
  `printf`/`puts`, C++ `std::cout << ... << std::endl`, R
  `print`/`cat`, Elixir `IO.puts`, Shell `echo`/`printf`), including
  string interpolation (`$name`, `${expr}`, Swift `\(expr)`, Elixir
  `#{expr}`) becoming `.ow` `${...}`
- Functions (`def`, `function`, `func`, `fn`, `fun`, Perl `sub`, R
  `name <- function(...)`, Elixir `def`/`defp` inside one `defmodule`,
  Shell `name() { ... }`, Java/C# `static` methods, Dart/C/C++ typed
  functions; parameter and return types dropped, defaults kept where
  they exist), `return`, `break`, `continue` (Perl `last`/`next`, R
  `next`)
- `if` / `else if` / `else` (Perl `elsif`, Elixir `unless`, Shell
  `if [ ... ]; then` / `[[ ... ]]` / `(( ... ))`), `while` (Elixir
  has none: use recursion; R `repeat` becomes `while true`)
- Counted loops (`range(...)`, `for (int i = 0; i < 6; i++)`,
  `for i := 0; i <= n; i++`, Rust `for i in 1..=5`, Lua numeric `for`,
  Kotlin `1..5`/`1 until 6`/`1..<6`, Swift `1...5`/`1..<6`, Perl
  `foreach my $i (1..5)`, R `1:5`/`seq_len(n)`/`seq_along(xs)`,
  Elixir `for i <- 1..5 do`, Shell `for ((i = 1; i <= 5; i++)); do`
  and `for i in {1..5}; do`) with step +1 only, and iteration over a
  list (`for (int x : xs)`, `foreach (var x in xs)`,
  `for (const x of xs)`, Go `range`, Perl `foreach my $x (@xs)`,
  Dart `for (var x in xs)`, C++ `for (int x : xs)`, Elixir
  `for x <- xs do`, Shell `for x in "${xs[@]}"; do`)
- Array/list literals (`int[] xs = {1, 2, 3};` becomes `[1, 2, 3]`,
  Kotlin `listOf(...)`, R `c(...)`, Perl `(1, 2, 3)`, Shell
  `xs=(1 2 3)`), indexing (R's 1-based `xs[1]` is rewritten to
  `xs[(1) - 1]`), `xs.length` / `xs.Length` / `xs.len()` /
  `xs.size` / `xs.count` / `length(xs)` / `scalar(@xs)` /
  `${#xs[@]}` becoming `len(xs)`, `Math.max`/`min`/`abs`,
  `maxOf`/`minOf`, `std::max`/`min`/`abs`
- Operators `&&`/`||`/`!`, `True`/`False`/`None`/`nil`/`undefined`/
  `TRUE`/`FALSE`/`NULL`/`nullptr`/`undef`, strict equality, Perl
  string comparisons (`eq`/`ne`/`lt`/...), Perl `.` and Elixir `<>`
  concatenation (both sides stringified), R `%%` and Elixir
  `rem(a, b)` becoming `%`, and string concatenation: where the
  source language coerces (`"total=" + total` in Java/C#/JS/Kotlin/
  Swift/Dart/C++), the translation wraps the non-text operands in
  `str(...)`, because `.ow` `+` refuses mixed types

Entry points become top-level code: Go `func main()`, Java
`public static void main(String[] args)`, C# `static void Main(...)`
(or C# top-level statements with no class at all), Rust `fn main()`,
Kotlin `fun main()` and Dart/C/C++ `main(...)`. Perl, Swift, R,
Elixir scripts and Shell are top-level statement programs already.
A plain Java/C# class or namespace wrapper and a single Elixir
`defmodule` wrapper are scaffolding and are dropped, as are Perl
`use strict;`/`use warnings;`/`use feature 'say';`, a Kotlin
`package` line, Dart `library ...;`, the standard C/C++ headers
(`stdio.h`, `stdlib.h`, `string.h`, `stdbool.h`, `math.h`,
`iostream`, `string`, `cstdio`, `cstdlib`, `cmath`), `#pragma once`,
C++ `using namespace std;` and Shell `set -...` option lines; each is
counted as scaffolding, never as translated code. Allman-style
opening braces on their own line are accepted.

Per-language notes for the fourth stage:

- **Perl**: `my $x`/`my @xs` declarations (hashes block), `sub` with
  a signature (`sub add ($a, $b) { ... }`) or a first
  `my ($a, $b) = @_;` line, `print` only with a visible trailing
  `\n` (or `say`), `length($s)`/`scalar(@xs)`. Imports other than
  the pragmas above, regex (`=~`), `bless`, method calls and
  filehandle prints block.
- **Kotlin**: `val`/`var` with annotations dropped (`List<Int>`
  allowed, nullable types block), `fun` with visibility modifiers,
  `listOf`/`arrayOf`, `maxOf`/`minOf`, `println` only (bare `print`
  blocks). Classes/objects, `when`, safe calls (`?.`), elvis (`?:`),
  lambdas, delegates and imports block.
- **Swift**: `let`/`var`, `func` whose parameters use the `_`
  external label (labeled parameters block, because `.ow` calls are
  positional), `print` with `\(expr)` interpolation. Imports,
  structs/classes/protocols/extensions, `guard`, optionals (`?.`,
  `??`, force-unwrap `x!`), `throws` and closures block.
- **Dart**: `var`/`final`/`const` and typed declarations
  (`int`, `String`, `List<int>`, ...), typed top-level functions and
  `void main()`, `print` with `$name`/`${expr}` interpolation.
  Imports, classes/mixins/extensions, `async`/`await`, arrow
  functions (`=>`), null-aware operators and `~/` block.
- **C**: typed declarations (`int xs[3] = {1, 2, 3};`,
  `const char *label = "...";` as text), typed functions and
  `int main(void)`, `printf` with plain `%d`/`%i`/`%u`/`%f`/`%g`/`%s`
  and a trailing `\n`, `puts`. Other preprocessor directives,
  structs/unions/enums, `typedef`, pointers (other than `char*`
  text), casts, `malloc`/`free`, `goto`, `switch`, `sizeof` and
  function prototypes block.
- **C++**: the C subset plus `std::string`, `auto`, range-for,
  `std::cout` chains ending in `std::endl`, `std::to_string`, and
  bare `cout`/`string` only after `using namespace std;`. Classes,
  namespaces, templates, `std::vector` and friends, references,
  `new`/`delete` and exceptions block.
- **R**: `name <- value` (or `=`), `name <- function(...)` with
  `return(...)` or a bare last expression, `c(...)` vectors,
  1-based indexing rewritten, `paste`/`paste0` (with `sep = ""` or
  `" "`), `length`/`nchar`. `library`, pipes (`%>%`), data frames,
  `list`/`matrix`, the apply family, formulas, `$` member access,
  `[[ ]]`, `NA` and integer division (`%/%`) block. R `print` adds a
  `[1]` prefix there; the translation prints the plain value.
- **Elixir**: one `defmodule` with `def`/`defp` (including
  `def name(args), do: expr`), script statements outside it,
  `IO.puts` only, `<>` concatenation, `rem`/`length`, calls into the
  file's own module (`Calc.add(...)` becomes `add(...)`). There is
  no `while` and no `return`: the last expression of a function body
  becomes the return value, and any statement after it blocks.
  Rebinding an outer variable inside `if`/`for` blocks, because it
  does not leak out in Elixir; accumulators must be restructured
  (recursion) instead of being faked. `case`/`cond`/`with`, pipes,
  maps, atoms, pattern matching, guards, multiple clauses, macros,
  processes and other modules (`Enum.`, `String.`, ...) block.
- **Shell**: `name=value` with no spaces, arrays `xs=(1 2 3)`,
  arithmetic `total=$((total + i))` and `((total += i))`, `echo`/
  `printf`, `if`/`while` with `[ ... ]` tests (`-eq`/`-lt`/`=`/...),
  `[[ ... ]]` with `&&`/`||`, or `(( ... ))`, functions whose
  parameters are named by leading `local a=$1` lines, and calls only
  to functions defined in the file. External commands, pipes,
  redirection, command substitution, background jobs, globs,
  `case`/`select`/`until`, `read`, `export`/`declare` and
  positional/special parameters (`$@`, `$?`, `$$`, bare `$1`) block.
  Shell functions return an exit status, not a value: `return` and
  `return 0` translate, other codes block, and a function that
  produces a value does so by `echo`-ing it to the caller.

## Source map

Every emitted line ends with a source-map comment naming its origin:

```ow
let total = 0  # owtoo: line 6
for i in 1..(5 + 1) {  # owtoo: line 7
  set total = total + i  # owtoo: line 8
}  # owtoo: line 9
print total  # owtoo: line 10
```

Scaffolding and unsupported lines become comments that carry the same
marker, so no source line silently disappears. The `--json` report
carries the same information as `mappings`
(`{source_line, output_line, construct}` per emitted line, with
`output_line` counting the two header comment lines).

## Honest coverage

Every translation reports measured coverage overall **and per
construct** (`variable: 3/3`, `for: 1/1`, `class: 0/1`, ...), in the
human report and in `--json` under `constructs`. The headline
percentage counts non-blank, non-comment source lines **excluding
scaffolding** (package/using lines, class wrappers, entry-point
signatures), which is reported separately so it cannot inflate the
number. Unsupported constructs are listed with line numbers and their
construct label: classes with inheritance, imports, async, closures,
exceptions, generics, object creation (`new`), method calls, ternary
expressions, single-line blocks, multi-line constructs, stepped loops
and friends are **not** silently approximated.

With unsupported lines the translation is **blocked**: exit code 1 and
no output file is written. `--allow-partial` writes the translation
anyway, with each unsupported line kept as a
`# owtoo: unsupported at line N: ...` comment for review.

## Fallback

For code outside the subset, in order of preference:

1. Rewrite the listed lines into the subset and translate again.
2. Pass `--allow-partial`, review every unsupported comment by hand,
   and finish the port manually. A reviewed `.ow` can then run inside
   OWSAP quarantine (`ow run --quarantine app.ow`).
3. Keep the original program on its own toolchain. OWSAP quarantine
   accepts `.ow` files only, so it does not sandbox the original
   original source directly; OWToO does not claim
   otherwise.

## Declared limits

- **Numeric model**: `.ow` numbers are not Java/C#/Rust/C/C++/Kotlin/
  Swift/Dart/Shell integers. `7 / 2` is `3.5` in `.ow`, not `3`;
  overflow, integer division and float formatting can differ. Perl
  and R `%`/`%%` take the sign of the divisor, `.ow` `%` the sign of
  the dividend. Type annotations are dropped, so the translation
  does not preserve static typing, and a declaration without an
  initializer becomes `null` (or `0`/`false`/`""` for typed
  declarations) rather than the source language's uninitialized
  state.
- **String equality**: Java `==` on strings compares references there
  and values in `.ow`; the subset does not rewrite it.
- **Objects**: only `static` Java/C# methods and fields translate.
  Instance methods/fields, constructors, custom return types and
  method calls block with their line number. The same applies to
  Kotlin/Swift/Dart/C++ classes and Elixir structs/protocols.
- **Implicit returns**: Rust/Ruby bare last expressions block; add an
  explicit `return ...;`. Elixir/R/Perl bare last expressions are
  the idiom there and become an explicit `return`, with any
  following statement in the same body blocking. Entry-point
  `return`/`return 0;` becomes a comment (`.ow` return is
  function-only) and later entry statements block as unreachable;
  a non-zero entry exit code blocks.
- **Print newlines**: forms that print without a newline block where
  the subset can tell (Kotlin `print`, Perl `print` without `\n`,
  C `printf` without a trailing `\n`, C++ `cout` without
  `std::endl`, Elixir `IO.write`, Shell `echo -n`). Formatted
  `printf` width/precision/flags and `%c` block.
- **Calls** are assumed to name functions defined in the same file
  (Shell enforces this; the other languages cannot tell a user
  function from a library one line-oriented, so common library
  entry points block by name and the rest is on the reviewer).
  Entry-point arguments (`args`, `argc`/`argv`) are not available
  in the translation.
- **One statement per line**: single-line blocks, several statements
  separated by `;`, and constructs spanning lines block instead of
  being mangled.
- Equivalence is never claimed beyond the subset and its tests.
  All nineteen languages now have a declared subset; later work
  widens subsets rather than claiming more.

## In the Launcher

The Launcher has an **OWToO translate** view listing all 19 languages. Paste code or choose a file, translate, inspect coverage, unsupported lines and the source map, save the `.ow`, and optionally run the saved file in OWSAP quarantine. Partial output is off by default.
