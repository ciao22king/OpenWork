#!/bin/sh
# Two or more `ow run` calls on the same project at the same time must give
# the same result and leave no broken lock or half-written file. The cache
# must invalidate when a source changes and must not rebuild when nothing
# changed.
#
# Usage: scripts/ci-concurrency.sh <ow>
set -eu

OW=${1:-}
if [ -z "$OW" ]; then
  echo "usage: scripts/ci-concurrency.sh <ow>" >&2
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
  echo "FAIL (concurrency): $*" >&2
  exit 1
}

WORK=$(mktemp -d "${TMPDIR:-/tmp}/openwork-parallel.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM
cd "$WORK"

echo "== four runs of a project that was never built"
# A folder holds one certificate, so every app gets its own folder.
mkdir -p app
"$OW" new project --lang c >/dev/null
"$OW" compile project -o app/project.ow >/dev/null

i=1
while [ "$i" -le 4 ]; do
  (
    "$OW" run app/project.ow -- ciao >"out.$i" 2>"err.$i"
    echo $? >"rc.$i"
  ) &
  i=$((i + 1))
done
wait || true

i=1
while [ "$i" -le 4 ]; do
  [ -f "rc.$i" ] || fail "run $i did not finish"
  code=$(cat "rc.$i")
  if [ "$code" != 0 ]; then
    echo "--- run $i stderr:" >&2
    cat "err.$i" >&2
    fail "run $i exited with $code"
  fi
  cmp out.1 "out.$i" || fail "run $i printed different output"
  i=$((i + 1))
done
[ -f err.1 ] || fail "no log from the parallel runs"

echo "== two different projects at the same time"
mkdir -p other-app
"$OW" new other --lang python >/dev/null
"$OW" compile other -o other-app/other.ow >/dev/null
(
  "$OW" run app/project.ow -- ciao >paired-c.out 2>paired-c.err
  echo $? >paired-c.rc
) &
(
  "$OW" run other-app/other.ow >paired-p.out 2>paired-p.err
  echo $? >paired-p.rc
) &
wait || true
[ "$(cat paired-c.rc)" = 0 ] || fail "the C project failed next to the Python project"
[ "$(cat paired-p.rc)" = 0 ] || fail "the Python project failed next to the C project"
cmp out.1 paired-c.out || fail "the C project changed its output"

echo "== the cache follows the contents"
printf '#include <stdio.h>\nint main(void) { puts("version one"); return 0; }\n' >project/main.c
"$OW" run app/project.ow >v1.out 2>v1.err
grep -q 'version one' v1.out || fail "the new source did not run"
"$OW" run app/project.ow >v1b.out 2>v1b.err
if grep -q 'building' v1b.err; then
  fail "an unchanged project was rebuilt"
fi
printf '#include <stdio.h>\nint main(void) { puts("version two"); return 0; }\n' >project/main.c
"$OW" run app/project.ow >v2.out 2>v2.err
grep -q 'version two' v2.out || fail "an edited source did not rebuild"

echo "OK (concurrency): parallel runs, two projects, and cache invalidation"
