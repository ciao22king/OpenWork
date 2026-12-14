#!/bin/sh
# A full delivery scenario: build projects in a folder whose name holds
# spaces, brackets and non-ASCII text; run them; move the folder and run them
# again from the cache; delete and rebuild; check the exit code.
#
# Usage: scripts/ci-e2e.sh <ow>
set -eu

OW=${1:-}
if [ -z "$OW" ]; then
  echo "usage: scripts/ci-e2e.sh <ow>" >&2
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
  echo "FAIL (e2e): $*" >&2
  exit 1
}

WORK=$(mktemp -d "${TMPDIR:-/tmp}/openwork-e2e.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM
cd "$WORK"

ODD="a folder with spaces (café) & more #1"
mkdir -p "$ODD"

echo "== create and run in [$ODD]"
# A folder holds one certificate, so every app gets its own folder.
mkdir -p "$ODD/hello-app" "$ODD/native-app"
"$OW" new "$ODD/hello" --lang python >/dev/null
"$OW" compile "$ODD/hello" -o "$ODD/hello-app/hello.ow" >/dev/null
out=$("$OW" run "$ODD/hello-app/hello.ow" -- ciao | tr -d '\r')
expected=$(printf 'Hello, ciao!\nhello from data.txt')
[ "$out" = "$expected" ] || fail "the Python app printed [$out]"

"$OW" new "$ODD/native" --lang c >/dev/null
"$OW" compile "$ODD/native" -o "$ODD/native-app/native.ow" >/dev/null
"$OW" run "$ODD/native-app/native.ow" -- ciao >first.out 2>first.err
"$OW" run "$ODD/native-app/native.ow" -- ciao >second.out 2>second.err
cmp first.out second.out || fail "two runs printed different output"
if grep -q 'building' second.err; then
  fail "an unchanged project was rebuilt"
fi

echo "== move the folder and run from the cache"
mkdir moved
mv "$ODD" "moved/renamed folder ü"
MOVED="moved/renamed folder ü"
"$OW" run "$MOVED/native-app/native.ow" -- ciao >moved.out 2>moved.err
cmp first.out moved.out || fail "the moved project printed different output"
"$OW" run "$MOVED/native-app/native.ow" -- ciao >moved2.out 2>moved2.err
cmp moved.out moved2.out || fail "the moved project changed its output"
if grep -q 'building' moved2.err; then
  fail "the moved project rebuilt twice"
fi

echo "== delete the app and compile it again"
rm "$MOVED/hello-app/hello.ow"
"$OW" compile "$MOVED/hello" -o "$MOVED/hello-app/hello.ow" --force >/dev/null
out=$("$OW" run "$MOVED/hello-app/hello.ow" -- ciao | tr -d '\r')
[ "$out" = "$expected" ] || fail "the rebuilt app printed [$out]"

echo "== the project folder is gone"
rm -rf "$MOVED/hello"
if "$OW" run "$MOVED/hello-app/hello.ow" -- ciao >/dev/null 2>gone.err; then
  fail "run succeeded without the project folder"
fi
grep -qi 'not found' gone.err || fail "the message does not say that the folder is missing"

echo "== the app decides the exit code"
mkdir exit7
printf 'import sys\nsys.exit(7)\n' >exit7/main.py
printf 'hello\n' >exit7/data.txt
"$OW" compile exit7 >/dev/null
set +e
"$OW" run exit7.ow >/dev/null 2>&1
code=$?
set -e
[ "$code" -eq 7 ] || fail "ow exited with $code instead of 7"

echo "== the .ow file in the odd folder still passes check and verify"
"$OW" check "$MOVED/hello-app/hello.ow" >/dev/null || fail "check rejected the app"
"$OW" verify "$MOVED/hello-app/hello.ow" >/dev/null || fail "verify rejected the app"

echo "OK (e2e): spaces, special characters, move, cache, rebuild, and exit codes"
