# OWToO corpus

The same three programs written in Python, JavaScript, Go, Ruby and
Shell, inside the declared OWToO subset (see `docs/owtoo.md`). This is
the seed corpus for Roadmap 2 phase 8 (OWToO Deep Fidelity): every
program must translate at 100% coverage and the translated `.ow` must
print exactly the shared `*.expected.txt`.

| Program | Constructs | Expected stdout |
| --- | --- | --- |
| `01-sum` | function, counted loops, `if`/`else`, string and number prints | `big`, `75`, `78` |
| `02-fizzbuzz` | modulo, `if`/`elif`/`else` chain, loop 1..10 | `1 2 Fizz 4 Buzz Fizz 7 8 Fizz Buzz` |
| `03-gcd` | bounded loop, nested branches, two accumulators (Euclid by subtraction, 48/36) | `12`, `3` |

Run the differential check (needs an `ow` binary):

```sh
OW=target/debug/ow sh examples/owtoo-corpus/check.sh
```

`check.sh` translates each file, runs the result and compares stdout
byte for byte with the expected file. A blocked translation or a
different output fails the check; nothing is `--allow-partial`.

## Why the programs look the way they do

Writing one program five times exposed subset gaps that the corpus
currently routes around instead of hiding. Each gap is a phase 8 task
in `docs/roadmap2.md`; when one is fixed, the corpus should adopt the
natural form and this list should shrink.

- **No list literal in Go**: `xs := []int{10, 20, 30}` blocks as a
  "single-line block", and index assignment (`xs[0] = 10`) blocks too,
  so no corpus program uses a list yet.
- **No condition-only loop in Go**: `for i < 3 { ... }` blocks as an
  unsupported `for` header, so loops are counted or bounded
  (`03-gcd` uses a guard loop instead of `while a != b`).
- **Go `i++` as a statement blocks** ("multi-line construct");
  `i += 1` is used instead.
- **Python f-strings are copied verbatim**: `print(f"big {total}")`
  reports 100% coverage but emits invalid `.ow`. Until fixed or
  blocked, the corpus prints label and value on separate lines.
- **Ruby interpolation is copied verbatim**: `puts "big #{total}"`
  reports 100% coverage but prints the literal `#{total}`. Same
  workaround as Python.
- **Python floor division is copied verbatim**: `n = n // 2` reports
  100% coverage but emits invalid `.ow`, so `03-gcd` avoids division.

The last three are the dangerous kind: coverage says 100% while the
output is wrong. Blocking them is worth more than translating them.

## Growing the corpus

Add a program only as a full row: same algorithm in every language,
one shared expected file, originals verified on their own toolchains
where available. Prefer programs from real use over toy constructs,
keep the license clear for anything copied from elsewhere, and record
every construct you had to route around above.
