#!/bin/sh
# End-to-end checks with unusual folder names: compile, run, move, run from
# the cache, delete the cache, rebuild, and keep the app exit code.
# Usage: scripts/test-e2e.sh <path-to-ow>
set -eu

ow=${1:-}
if [ -z "$ow" ]; then
  echo "usage: scripts/test-e2e.sh <path-to-ow>" >&2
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

work=$(mktemp -d "${TMPDIR:-/tmp}/ow-e2e.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

line() {
  printf '%s' "$1" | tr -d '\r'
}

# A folder name with spaces, accents, brackets, an ampersand and a dollar.
# The dollar and the braces are special for .ow string interpolation too.
first="$work/naïve café (1) & \${x}"
second="$work/moved here [2] \$y"
mkdir -p "$first" "$second"

# --- A Python project in the unusual folder --------------------------------
project="$first/my project"
mkdir -p "$project" "$first/py-out"
printf 'import sys\nprint("python e2e " + sys.argv[1])\n' >"$project/main.py"
printf 'notes\n' >"$project/notes.txt"

"$ow" compile "$project" -o "$first/py-out/my project.ow" >/dev/null ||
  fail "compile in a folder with special characters"
[ -f "$first/py-out/my project.ow" ] || fail "compile did not write the app"
out=$("$ow" run "$first/py-out/my project.ow" -- ciao) ||
  fail "run in a folder with special characters"
[ "$(line "$out")" = "python e2e ciao" ] || fail "unexpected output: [$out]"

# The second run must not compile again: the cache is reused.
"$ow" run "$first/py-out/my project.ow" -- ciao >/dev/null 2>second.txt ||
  fail "second run in place"
if grep -qi 'compil' second.txt; then
  fail "the second run reported a build: $(cat second.txt)"
fi

# --- A C project, which has a real build step and a real cache -------------
cproj="$first/c project"
mkdir -p "$cproj" "$first/c-out"
cat >"$cproj/main.c" <<'EOF'
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) {
    printf("c e2e %s\n", argc > 1 ? argv[1] : "none");
    return argc > 2 ? atoi(argv[2]) : 0;
}
EOF
"$ow" compile "$cproj" -o "$first/c-out/c project.ow" >/dev/null ||
  fail "compile the C project"
out=$("$ow" run "$first/c-out/c project.ow" -- ciao) || fail "run the C project"
[ "$(line "$out")" = "c e2e ciao" ] || fail "unexpected C output: [$out]"

# A cache hit: no build message and the same output.
"$ow" run "$first/c-out/c project.ow" -- ciao >c2.txt 2>c2.err || fail "second C run"
if grep -qi 'compiling' c2.err; then
  fail "the second C run rebuilt: $(cat c2.err)"
fi

# An app exit code reaches the caller.
set +e
"$ow" run "$first/c-out/c project.ow" -- ciao 7 >/dev/null 2>&1
rc=$?
set -e
[ "$rc" = 7 ] || fail "ow run returned $rc, expected 7"

# A changed source invalidates the cache.
printf '/* touched */\n' >>"$cproj/main.c"
"$ow" run "$first/c-out/c project.ow" -- ciao >/dev/null 2>c3.err || fail "run after an edit"
grep -qi 'compiling' c3.err || fail "an edited source did not invalidate the cache"

# Deleting the build cache and the app rebuilds both.
rm -rf "${TMPDIR:-/tmp}/openwork"
rm -f "$first/c-out/c project.ow" "$first/c-out/certificate.json"
"$ow" compile "$cproj" -o "$first/c-out/c project.ow" >/dev/null ||
  fail "compile after deleting the app and the cache"
out=$("$ow" run "$first/c-out/c project.ow" -- again) || fail "run after deleting the cache"
[ "$(line "$out")" = "c e2e again" ] || fail "unexpected output after a rebuild: [$out]"

# --- Move the project and the app to another folder ------------------------
mkdir -p "$second/moved-out"
mv "$cproj" "$second/moved project"
mv "$first/c-out/c project.ow" "$second/moved-out/c project.ow"
mv "$first/c-out/certificate.json" "$second/moved-out/certificate.json"
"$ow" compile "$second/moved project" -o "$second/moved-out/c project.ow" --force >/dev/null ||
  fail "compile the moved project"
out=$("$ow" run "$second/moved-out/c project.ow" -- moved) || fail "run the moved project"
[ "$(line "$out")" = "c e2e moved" ] || fail "unexpected output after the move: [$out]"
"$ow" verify "$second/moved-out/c project.ow" >/dev/null ||
  fail "verify rejects a freshly compiled app"

# --- Several languages in one project: the fixed order decides ------------
mixed="$second/mixed project"
mkdir -p "$mixed" "$second/mixed-out"
printf 'printf("julia")\n' >"$mixed/main.jl"
printf 'print("python mixed")\n' >"$mixed/main.py"
"$ow" compile "$mixed" -o "$second/mixed-out/mixed.ow" >/dev/null ||
  fail "compile a mixed project"
out=$("$ow" run "$second/mixed-out/mixed.ow") || fail "run a mixed project"
[ "$(line "$out")" = "python mixed" ] || fail "the language order changed: [$out]"

# --- A missing tool names the exact command -------------------------------
mkdir -p "$first/nope" "$first/nope-out" "$work/empty-path"
printf 'print("hi")\n' >"$first/nope/main.pl"
"$ow" compile "$first/nope" -o "$first/nope-out/nope.ow" >/dev/null ||
  fail "compile a Perl project"
set +e
PATH="$work/empty-path" "$ow" run "$first/nope-out/nope.ow" >/dev/null 2>nope.err
rc=$?
set -e
[ "$rc" != 0 ] || fail "a project ran without its tool"
grep -q 'perl' nope.err || fail "the missing tool message does not name perl: $(cat nope.err)"

echo "OK e2e: special folder names, cache hit, rebuild, move, exit codes"
