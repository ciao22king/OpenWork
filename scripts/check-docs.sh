#!/bin/sh
# Check the code blocks of the documents:
# 1. every `ow` command a ```sh block uses is a real command;
# 2. the complete sessions in docs/examples.md run and print what they say.
# The ```ow programs in every document are compiled and run by the Rust test
# `doc_examples_compile_and_run`.
# Usage: scripts/check-docs.sh <path-to-ow>
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
ow=${1:-}
if [ -z "$ow" ]; then
  echo "usage: scripts/check-docs.sh <path-to-ow>" >&2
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

work=$(mktemp -d "${TMPDIR:-/tmp}/ow-docs.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
owdir=$(dirname "$ow")

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

commands="new check run test repl lsp fmt compile verify info languages clean doctor install installed uninstall launch completions scan secret trust data schedule history logs config service open update rollback translate keygen sign ps kill inspect migrate portable sandbox lint profile gui registry sync policy plugin stability payments register unregister search update-check"
blocks=0
ran=0
skipped=0

for doc in "$root/README.md" "$root/CHANGELOG.md" "$root"/docs/*.md; do
  [ -f "$doc" ] || continue
  # Split every fenced block into its own file.
  rm -f "$work"/block.*
  awk -v out="$work" '
    /^```/ {
      if (inside) { close(file); inside = 0 }
      else {
        info = $0
        sub(/^```/, "", info)
        count++
        file = out "/block." count "." (info == "" ? "txt" : info)
        inside = 1
      }
      next
    }
    inside { print >> file }
  ' "$doc"

  for file in "$work"/block.*; do
    [ -f "$file" ] || continue
    blocks=$((blocks + 1))
    case $file in
      *.sh) ;;
      *) continue ;;
    esac

    # 1. Every `ow` command in the block must be a command the runner has.
    while IFS= read -r line; do
      case $line in
        ow\ *) ;;
        *) continue ;;
      esac
      sub=${line#ow }
      # Word splitting is wanted here: the first word is the command.
      # shellcheck disable=SC2086
      set -- $sub
      known=0
      for name in $commands; do
        [ "$1" = "$name" ] && known=1
      done
      [ "$known" = 1 ] || fail "$(basename "$doc") uses an unknown ow command: $line"
    done <"$file"

    # 2. Only docs/examples.md holds complete sessions that create their own
    # project. The other documents show one command that needs a file the
    # reader made first, so their blocks are checked, not run.
    case $doc in
      */docs/examples.md) ;;
      *)
        echo "skip: $(basename "$doc") block $(basename "$file" | cut -d. -f2) is a fragment"
        skipped=$((skipped + 1))
        continue
        ;;
    esac
    # Dart, Kotlin and Swift need a large toolchain download. Their own CI
    # jobs run them, so their blocks are reported here and not run twice.
    block_lang=$(grep -o '\--lang [a-z]*' "$file" | head -1)
    case $block_lang in
      *dart | *kotlin | *swift)
        echo "skip: docs/examples.md block for ${block_lang#--lang } runs in its own CI job"
        skipped=$((skipped + 1))
        continue
        ;;
    esac
    if ! grep -q '^ow new ' "$file"; then
      echo "skip: docs/examples.md block does not start with 'ow new'"
      skipped=$((skipped + 1))
      continue
    fi

    dir=$(mktemp -d "$work/run.XXXXXX")
    last=""
    while IFS= read -r cmd; do
      case $cmd in
        ow\ *) ;;
        *) continue ;;
      esac
      # The line is a command for the shell, so the words must split.
      # shellcheck disable=SC2086
      out=$(cd "$dir" && PATH="$owdir:$PATH" $cmd 2>&1) || {
        echo "$out"
        fail "$(basename "$doc") failed: $cmd"
      }
      case $cmd in
        ow\ run*) last=$out ;;
      esac
    done <"$file"
    [ -n "$last" ] || fail "$(basename "$doc") block has no 'ow run' line"
    case $last in
      *"Hello, ciao!"*) ;;
      *) fail "$(basename "$doc") block printed [$last]" ;;
    esac
    ran=$((ran + 1))
  done
done

[ "$blocks" -gt 0 ] || fail "no fenced code block found in the documents"
[ "$ran" -gt 0 ] || fail "no document block was run"
echo "OK docs: $blocks code blocks, $ran blocks ran, $skipped blocks checked but not run"
