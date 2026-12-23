#!/bin/sh
# Differential check for the OWToO corpus: translate every program,
# run the .ow output, and compare stdout with the shared expected file.
# Usage: OW=/path/to/ow sh examples/owtoo-corpus/check.sh
set -eu
ow=${OW:-ow}
dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
for src in "$dir"/*.py "$dir"/*.js "$dir"/*.go "$dir"/*.rb "$dir"/*.sh; do
    case "$src" in */check.sh) continue ;; esac
    name=$(basename "$src")
    prog=${name%.*}
    if ! "$ow" translate "$src" -o "$tmp/$name.ow" >"$tmp/$name.log" 2>&1; then
        echo "BLOCKED $name"
        cat "$tmp/$name.log"
        fail=1
        continue
    fi
    if "$ow" run "$tmp/$name.ow" >"$tmp/$name.out" 2>&1 \
        && cmp -s "$tmp/$name.out" "$dir/$prog.expected.txt"; then
        echo "OK $name"
    else
        echo "DIFF $name: got [$(tr '\n' ' ' <"$tmp/$name.out")] want [$(tr '\n' ' ' <"$dir/$prog.expected.txt")]"
        fail=1
    fi
done
exit "$fail"
