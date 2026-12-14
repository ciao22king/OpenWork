#!/bin/sh
# Check one language end to end: create a project with `ow new`, compile it,
# run it with arguments, check its exit code, and check two error cases.
#
# Usage: scripts/ci-language.sh <ow> <language>
#
# CI_ALLOW_MISSING=1 turns a missing tool into a skip. Use it only on a
# computer that does not have every tool; CI never sets it.
set -eu

OW=${1:-}
NAME=${2:-}
if [ -z "$OW" ] || [ -z "$NAME" ]; then
  echo "usage: scripts/ci-language.sh <ow> <language>" >&2
  exit 2
fi
if [ ! -x "$OW" ]; then
  echo "not executable: $OW" >&2
  exit 2
fi
case $OW in
  /* | [A-Za-z]:*) ;;
  *) OW=$(cd "$(dirname "$OW")" && pwd)/$(basename "$OW") ;;
esac

fail() {
  echo "FAIL ($NAME): $*" >&2
  exit 1
}

tool_of() {
  case $1 in
    python) echo python3 ;;
    javascript) echo node ;;
    typescript) echo tsc ;;
    ruby) echo ruby ;;
    perl) echo perl ;;
    php) echo php ;;
    java) echo javac ;;
    kotlin) echo kotlinc ;;
    csharp) echo dotnet ;;
    swift) echo swift ;;
    dart) echo dart ;;
    go) echo go ;;
    c) echo cc ;;
    cpp) echo c++ ;;
    rust) echo cargo ;;
    lua) echo lua ;;
    r) echo Rscript ;;
    elixir) echo elixir ;;
    shell) echo bash ;;
    *) echo "" ;;
  esac
}

TOOL=$(tool_of "$NAME")
[ -n "$TOOL" ] || fail "unknown language"

tool_found() {
  case $NAME in
    lua)
      command -v lua >/dev/null 2>&1 ||
        command -v lua5.4 >/dev/null 2>&1 ||
        command -v lua5.3 >/dev/null 2>&1
      ;;
    python)
      command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1
      ;;
    *) command -v "$TOOL" >/dev/null 2>&1 ;;
  esac
}

if ! tool_found; then
  if [ "${CI_ALLOW_MISSING:-0}" = 1 ]; then
    echo "SKIP ($NAME): $TOOL is not installed (CI_ALLOW_MISSING=1)"
    exit 0
  fi
  fail "$TOOL is not installed; the job must install it (see ow languages)"
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/openwork-ci-language.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM
cd "$WORK"

echo "== $NAME: ow new, ow compile, ow run"
"$OW" new project --lang "$NAME" >/dev/null
[ -f project/data.txt ] || fail "ow new did not write data.txt"
# Every app has its own folder: a folder holds one certificate.
mkdir -p app
"$OW" compile project -o app/project.ow >/dev/null
[ -f app/project.ow ] || fail "ow compile did not write the app"

out=$("$OW" run app/project.ow -- ciao | tr -d '\r')
expected=$(printf 'Hello, ciao!\nhello from data.txt')
[ "$out" = "$expected" ] || fail "run printed [$out], expected [$expected]"

out=$("$OW" run app/project.ow -- "Ada Lovelace" | tr -d '\r')
expected=$(printf 'Hello, Ada Lovelace!\nhello from data.txt')
[ "$out" = "$expected" ] || fail "an argument with a space printed [$out]"

echo "== $NAME: exit code"
mkdir exit7
printf 'hello from data.txt\n' >exit7/data.txt
case $NAME in
  python)
    printf 'import sys\nsys.exit(7)\n' >exit7/main.py
    ;;
  javascript)
    printf 'process.exit(7);\n' >exit7/main.js
    ;;
  typescript)
    printf '// @ts-nocheck\nprocess.exit(7);\n' >exit7/main.ts
    ;;
  ruby)
    printf 'exit 7\n' >exit7/main.rb
    ;;
  perl)
    printf 'exit 7;\n' >exit7/main.pl
    ;;
  php)
    printf '<?php\nexit(7);\n' >exit7/main.php
    ;;
  java)
    cat >exit7/Main.java <<'JAVA'
public class Main {
    public static void main(String[] args) {
        System.exit(7);
    }
}
JAVA
    ;;
  kotlin)
    printf 'fun main() { System.exit(7) }\n' >exit7/Main.kt
    ;;
  csharp)
    cp project/app.csproj exit7/app.csproj
    printf 'class Program { static void Main() { System.Environment.Exit(7); } }\n' >exit7/Program.cs
    ;;
  swift)
    printf 'import Foundation\nexit(7)\n' >exit7/main.swift
    ;;
  dart)
    printf "import 'dart:io';\nvoid main() { exit(7); }\n" >exit7/main.dart
    ;;
  go)
    printf 'package main\n\nimport "os"\n\nfunc main() { os.Exit(7) }\n' >exit7/main.go
    ;;
  c)
    printf '#include <stdio.h>\nint main(void) { return 7; }\n' >exit7/main.c
    ;;
  cpp)
    printf 'int main() { return 7; }\n' >exit7/main.cpp
    ;;
  rust)
    printf 'fn main() { std::process::exit(7); }\n' >exit7/main.rs
    ;;
  lua)
    printf 'os.exit(7)\n' >exit7/main.lua
    ;;
  r)
    printf 'quit(status = 7)\n' >exit7/main.R
    ;;
  elixir)
    printf 'System.halt(7)\n' >exit7/main.exs
    ;;
  shell)
    printf '#!/usr/bin/env bash\nexit 7\n' >exit7/main.sh
    ;;
esac
mkdir -p app7
"$OW" compile exit7 -o app7/exit7.ow >/dev/null
set +e
"$OW" run app7/exit7.ow >exit7.out 2>exit7.err
code=$?
set -e
[ "$code" -eq 7 ] || fail "the app exited with $code instead of 7"
[ -s exit7.out ] && fail "the exit-code app printed $(cat exit7.out)"

echo "== $NAME: error cases"
printf 'print (\n' >broken.ow
if "$OW" check broken.ow >/dev/null 2>&1; then
  fail "check accepted a broken .ow file"
fi

# A project that was never built needs its tool, so an empty PATH must fail
# with a message instead of a silent success or a panic.
mkdir missing-tool
"$OW" new missing-tool/project --lang "$NAME" >/dev/null
"$OW" compile missing-tool/project -o missing-tool/project.ow >/dev/null
mkdir empty-path
if PATH="$WORK/empty-path" "$OW" run missing-tool/project.ow >/dev/null 2>missing.err; then
  fail "run succeeded with an empty PATH"
fi
[ -s missing.err ] || fail "run printed no message when the tool was missing"

echo "OK ($NAME): new, compile, run, arguments, exit code, and error cases"
