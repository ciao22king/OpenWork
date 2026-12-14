# Examples

For each language: create the project, compile it, and run it. The order is the
supported language order: the first one present in the project wins.

## Python

```sh
ow new example --lang python
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## JavaScript

```sh
ow new example --lang javascript
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## TypeScript

```sh
ow new example --lang typescript
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Ruby

```sh
ow new example --lang ruby
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Perl

```sh
ow new example --lang perl
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## PHP

```sh
ow new example --lang php
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Java

```sh
ow new example --lang java
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Kotlin

```sh
ow new example --lang kotlin
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## C#

```sh
ow new example --lang csharp
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Swift

OpenWork runs a single file with `swift <file>`. A Swift Package project
(`Package.swift`) is not supported, and the `Package.swift` file is ignored.

```sh
ow new example --lang swift
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Dart

```sh
ow new example --lang dart
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Go

```sh
ow new example --lang go
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## C

```sh
ow new example --lang c
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## C++

```sh
ow new example --lang cpp
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Rust

```sh
ow new example --lang rust
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Lua

```sh
ow new example --lang lua
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## R

```sh
ow new example --lang r
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Elixir

OpenWork runs an `.exs` script. Compiled `.ex` files are not supported:
`ow compile` says so and asks for an `.exs` script.

```sh
ow new example --lang elixir
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Shell

```sh
ow new example --lang shell
ow compile example
ow run example.ow -- ciao
```

Expected output:

```text
Hello, ciao!
hello from data.txt
```

## Clean the build cache

Compiled files live in the temporary folder, one folder per project. When a
project moves or is deleted, its folder is no longer used. `ow clean` removes
those folders; `--dry-run` lists them and removes nothing.

```sh
ow new example --lang python
ow compile example
ow run example.ow -- ciao
ow clean --dry-run
```

## Check the environment

`ow doctor` says for every one of the nineteen languages whether its tool is
there, which version it is, and how to install it when it is missing. Add
`--lang <language>` for one language, `--json` for a script, and
`--allow-missing` to keep exit 0 when something is missing.

```sh
ow new example --lang python
ow compile example
ow run example.ow -- ciao
ow doctor --lang python
```
