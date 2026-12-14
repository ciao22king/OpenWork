#!/bin/sh
# Build the C logic core with every warning turned into an error, with two
# compilers, and run its tests under the address and undefined-behavior
# sanitizers.
#
# Usage: scripts/ci-c-core.sh
# CI_C_COMPILERS overrides the compiler list (default: gcc clang).
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

COMPILERS=${CI_C_COMPILERS:-"gcc clang"}
OUT=${TMPDIR:-/tmp}/openwork-c-core
mkdir -p "$OUT"

for cc in $COMPILERS; do
  if ! command -v "$cc" >/dev/null 2>&1; then
    echo "$cc is not installed" >&2
    exit 1
  fi
  echo "== $cc: strict build of c/logic.c"
  "$cc" -std=c11 -Wall -Wextra -Werror -pedantic -c c/logic.c -o "$OUT/logic-$cc.o"
done

SANITIZER=${CI_C_SANITIZER:-gcc}
command -v "$SANITIZER" >/dev/null 2>&1 || {
  echo "$SANITIZER is not installed" >&2
  exit 1
}
echo "== $SANITIZER: address and undefined-behavior sanitizers"
"$SANITIZER" -std=c11 -Wall -Wextra -Werror -pedantic \
  -fsanitize=address,undefined -fno-omit-frame-pointer -g \
  -Ic c/logic.c c/tests/logic_test.c -lm -o "$OUT/logic-sanitized"
ASAN_OPTIONS=detect_leaks=1 "$OUT/logic-sanitized"

echo "C core checks passed."
