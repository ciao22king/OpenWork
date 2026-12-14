#!/bin/sh
# Run one language end to end: `ow new`, `ow compile`, `ow run` with
# arguments, the app exit code, a broken source, and a second run that must
# come from the build cache.
# Usage: scripts/test-language.sh <language> <path-to-ow>
set -eu

lang=${1:-}
ow=${2:-}
if [ -z "$lang" ] || [ -z "$ow" ]; then
  echo "usage: scripts/test-language.sh <language> <path-to-ow>" >&2
  exit 2
fi
case $ow in
  /* | [A-Za-z]:*) ;;
  *) ow=$(cd "$(dirname "$ow")" && pwd)/$(basename "$ow") ;;
esac
if [ ! -x "$ow" ]; then
  echo "not executable: $ow" >&2
  exit 2
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/ow-lang.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

fail() {
  echo "FAIL [$lang] $*" >&2
  exit 1
}

# One line per case; Windows writes CRLF, so drop the CR before comparing.
line() {
  printf '%s' "$1" | tr -d '\r'
}

expected='Hello, ciao!
hello from data.txt'

# The C# project needs a project file next to its source.
write_csproj() {
  printf '%s\n' '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net8.0</TargetFramework><Nullable>disable</Nullable></PropertyGroup></Project>' >"$1/app.csproj"
}

# A program that exits with code 3.
write_exit_source() {
  dir=$1
  mkdir -p "$dir"
  case $lang in
    python) printf 'import sys\nsys.exit(3)\n' >"$dir/main.py" ;;
    javascript) printf 'process.exit(3);\n' >"$dir/main.js" ;;
    typescript) printf '// @ts-nocheck\nprocess.exit(3);\n' >"$dir/main.ts" ;;
    ruby) printf 'exit 3\n' >"$dir/main.rb" ;;
    perl) printf 'exit 3;\n' >"$dir/main.pl" ;;
    php) printf '<?php exit(3);\n' >"$dir/main.php" ;;
    java) printf 'public class Main { public static void main(String[] a) { System.exit(3); } }\n' >"$dir/Main.java" ;;
    kotlin) printf 'fun main() { kotlin.system.exitProcess(3) }\n' >"$dir/Main.kt" ;;
    csharp) write_csproj "$dir"; printf 'class Program { static int Main() { return 3; } }\n' >"$dir/Program.cs" ;;
    swift) printf 'import Foundation\nexit(3)\n' >"$dir/main.swift" ;;
    dart) printf "import 'dart:io';\nvoid main() { exit(3); }\n" >"$dir/main.dart" ;;
    go) printf 'package main\n\nimport "os"\n\nfunc main() { os.Exit(3) }\n' >"$dir/main.go" ;;
    c) printf 'int main(void) { return 3; }\n' >"$dir/main.c" ;;
    cpp) printf 'int main() { return 3; }\n' >"$dir/main.cpp" ;;
    rust) printf 'fn main() { std::process::exit(3); }\n' >"$dir/main.rs" ;;
    lua) printf 'os.exit(3)\n' >"$dir/main.lua" ;;
    r) printf 'quit(status = 3)\n' >"$dir/main.R" ;;
    elixir) printf 'System.halt(3)\n' >"$dir/main.exs" ;;
    shell) printf 'exit 3\n' >"$dir/main.sh" ;;
    *) fail "no exit program for $lang" ;;
  esac
}

# A program with a syntax error: the tool must report it and `ow run` must
# fail instead of printing something.
write_broken_source() {
  dir=$1
  mkdir -p "$dir"
  case $lang in
    python) printf 'def build(:\n' >"$dir/main.py" ;;
    javascript) printf 'function (\n' >"$dir/main.js" ;;
    typescript) printf 'const = ;\n' >"$dir/main.ts" ;;
    ruby) printf 'def build(\n' >"$dir/main.rb" ;;
    perl) printf 'sub build {\n' >"$dir/main.pl" ;;
    php) printf '<?php function build(\n' >"$dir/main.php" ;;
    java) printf 'public class Main { public static void main(String[] a) { this is not Java } }\n' >"$dir/Main.java" ;;
    kotlin) printf 'fun main( {\n' >"$dir/Main.kt" ;;
    csharp) write_csproj "$dir"; printf 'class Program { static void Main( { } }\n' >"$dir/Program.cs" ;;
    swift) printf 'func build(\n' >"$dir/main.swift" ;;
    dart) printf 'void main( {\n' >"$dir/main.dart" ;;
    go) printf 'package main\n\nfunc main( {\n' >"$dir/main.go" ;;
    c) printf 'int main(void) { this is not C }\n' >"$dir/main.c" ;;
    cpp) printf 'int main() { this is not C++ }\n' >"$dir/main.cpp" ;;
    rust) printf 'fn main( {\n' >"$dir/main.rs" ;;
    lua) printf 'function build(\n' >"$dir/main.lua" ;;
    r) printf 'build <- function( {\n' >"$dir/main.R" ;;
    elixir) printf 'defmodule Broken do\n' >"$dir/main.exs" ;;
    shell) printf 'if [ ; then\n' >"$dir/main.sh" ;;
    *) fail "no broken program for $lang" ;;
  esac
}

# 1. A generated project prints the greeting and the data file.
mkdir "$work/new"
cd "$work/new"
"$ow" new "proj-$lang" --lang "$lang" >/dev/null || fail "ow new --lang $lang"
"$ow" compile "proj-$lang" >/dev/null || fail "ow compile"
out=$("$ow" run "proj-$lang.ow" -- ciao) || fail "ow run"
[ "$(line "$out")" = "$expected" ] || fail "unexpected output: [$out]"

# 2. The second run comes from the cache and prints the same text.
out=$("$ow" run "proj-$lang.ow" -- ciao) || fail "second ow run"
[ "$(line "$out")" = "$expected" ] || fail "cache run changed the output: [$out]"

# 3. Extra arguments do not change the app output.
out=$("$ow" run "proj-$lang.ow" -- ciao "second argument") || fail "ow run with two arguments"
[ "$(line "$out")" = "$expected" ] || fail "unexpected output with two arguments: [$out]"

# 4. The app exit code comes back through `ow run`.
# `ow compile` writes certificate.json beside the app, so each app needs its
# own folder.
mkdir "$work/exit"
write_exit_source "$work/exit/exit-app"
cd "$work/exit"
"$ow" compile exit-app >/dev/null || fail "ow compile (exit case)"
set +e
"$ow" run exit-app.ow >/dev/null 2>&1
rc=$?
set -e
[ "$rc" = 3 ] || fail "ow run returned $rc, expected the app exit code 3"

# 5. A source with a syntax error fails instead of printing something.
mkdir "$work/broken"
write_broken_source "$work/broken/broken-app"
cd "$work/broken"
"$ow" compile broken-app >/dev/null || fail "ow compile (broken case)"
set +e
"$ow" run broken-app.ow >/dev/null 2>err.txt
rc=$?
set -e
[ "$rc" != 0 ] || fail "ow run accepted a broken $lang source"
[ -s err.txt ] || fail "ow run failed without a message"

echo "OK [$lang] new, compile, run, exit code, error case and cache"
