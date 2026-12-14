#!/bin/sh
# Check the build cache and two runs at the same time.
# Usage: scripts/test-cache.sh <path-to-ow>
set -eu

ow=${1:-}
if [ -z "$ow" ]; then
  echo "usage: scripts/test-cache.sh <path-to-ow>" >&2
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

work=$(mktemp -d "${TMPDIR:-/tmp}/ow-cache.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

project="$work/project"
mkdir -p "$project"
cat >"$project/main.c" <<'EOF'
#include <stdio.h>
int main(void) {
    printf("cache ok\n");
    return 0;
}
EOF
# Each app has its own folder: `ow compile` writes certificate.json beside the
# app, and one folder holds one certificate.
mkdir -p "$work/app"
"$ow" compile "$project" -o "$work/app/project.ow" >/dev/null || fail "compile"
app="$work/app/project.ow"

# A first run builds.
"$ow" run "$app" >/dev/null 2>first.err || fail "first run"
grep -qi 'compiling' first.err || fail "the first run did not build"

# A second run reuses the cache.
"$ow" run "$app" >/dev/null 2>second.err || fail "second run"
if grep -qi 'compiling' second.err; then
  fail "an unchanged project rebuilt: $(cat second.err)"
fi

# A newer timestamp alone must not invalidate the cache: the contents did not
# change. A file system with one-second timestamps must not hide an edit
# either, so the cache compares contents.
touch "$project/main.c"
"$ow" run "$app" >/dev/null 2>touched.err || fail "run after touch"
if grep -qi 'compiling' touched.err; then
  fail "a new timestamp without an edit rebuilt: $(cat touched.err)"
fi

# A changed source invalidates the cache.
printf '/* edit */\n' >>"$project/main.c"
"$ow" run "$app" >/dev/null 2>edited.err || fail "run after an edit"
grep -qi 'compiling' edited.err || fail "an edited source did not rebuild"

# Two runs at the same time on the same project must both succeed with the
# right output. Run them right after an edit, so both want to build.
printf '/* edit again */\n' >>"$project/main.c"
"$ow" run "$app" >out1.txt 2>err1.txt &
pid1=$!
"$ow" run "$app" >out2.txt 2>err2.txt &
pid2=$!
wait "$pid1" || fail "the first parallel run failed: $(cat err1.txt)"
wait "$pid2" || fail "the second parallel run failed: $(cat err2.txt)"
[ "$(tr -d '\r' <out1.txt)" = "cache ok" ] || fail "the first parallel run printed [$(cat out1.txt)]"
[ "$(tr -d '\r' <out2.txt)" = "cache ok" ] || fail "the second parallel run printed [$(cat out2.txt)]"

# A source that does not compile must fail both runs and leave no lock that
# blocks the next run.
broken="$work/broken"
mkdir -p "$broken" "$work/broken-app"
printf 'int main(void) { this is not C }\n' >"$broken/main.c"
"$ow" compile "$broken" -o "$work/broken-app/broken.ow" >/dev/null ||
  fail "compile the broken project"
set +e
"$ow" run "$work/broken-app/broken.ow" >/dev/null 2>&1
first_rc=$?
start=$(date +%s)
"$ow" run "$work/broken-app/broken.ow" >/dev/null 2>&1
second_rc=$?
elapsed=$(( $(date +%s) - start ))
set -e
[ "$first_rc" != 0 ] || fail "a broken C project ran"
[ "$second_rc" != 0 ] || fail "a broken C project ran on the second try"
[ "$elapsed" -lt 20 ] || fail "the second run waited $elapsed s for a lock"

echo "OK cache: hit, content-based invalidation, two parallel runs, no stale lock"
