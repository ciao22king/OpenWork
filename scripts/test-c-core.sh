#!/bin/sh
# Check the C logic core: strict warnings on each compiler, then its own
# tests built with AddressSanitizer and UndefinedBehaviorSanitizer.
# Usage: scripts/test-c-core.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/c/logic.c"
inc="$root/c"
work=$(mktemp -d "${TMPDIR:-/tmp}/ow-c-core.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

strict="-std=c99 -Wall -Wextra -Werror -pedantic"
seen=0
for cc in gcc clang; do
  if ! command -v "$cc" >/dev/null 2>&1; then
    echo "skip: $cc missing"
    continue
  fi
  "$cc" $strict -I "$inc" -c "$src" -o "$work/logic-$cc.o" ||
    fail "$cc rejects the C core with $strict"
  echo "strict OK: $cc"
  seen=$((seen + 1))
done
[ "$seen" -ge 1 ] || fail "no C compiler found (install gcc or clang)"

# The tests of the C core. They run here, not in the Rust test suite, so a
# memory error in the C code shows up as a sanitizer error and not as a crash
# of the whole Rust test binary.
cat >"$work/test_logic.c" <<'EOF'
#include "logic.h"

#include <math.h>
#include <stdio.h>

static int failures;

static void check(double actual, double wanted, const char *name) {
    if (fabs(actual - wanted) > 1e-9) {
        printf("FAIL %s: %f != %f\n", name, actual, wanted);
        failures++;
    }
}

static void status(ow_logic_status actual, ow_logic_status wanted, const char *name) {
    if (actual != wanted) {
        printf("FAIL %s: status %d != %d\n", name, (int)actual, (int)wanted);
        failures++;
    }
}

int main(void) {
    double out = 0.0;

    status(ow_logic_add(2.0, 3.0, &out), OW_LOGIC_OK, "add status");
    check(out, 5.0, "add");
    status(ow_logic_subtract(2.0, 3.0, &out), OW_LOGIC_OK, "subtract status");
    check(out, -1.0, "subtract");
    status(ow_logic_multiply(2.0, 3.0, &out), OW_LOGIC_OK, "multiply status");
    check(out, 6.0, "multiply");
    status(ow_logic_divide(6.0, 4.0, &out), OW_LOGIC_OK, "divide status");
    check(out, 1.5, "divide");
    status(ow_logic_remainder(7.0, 4.0, &out), OW_LOGIC_OK, "remainder status");
    check(out, 3.0, "remainder");
    status(ow_logic_negate(4.0, &out), OW_LOGIC_OK, "negate status");
    check(out, -4.0, "negate");
    status(ow_logic_absolute(-4.5, &out), OW_LOGIC_OK, "absolute status");
    check(out, 4.5, "absolute");
    status(ow_logic_minimum(3.0, 8.0, &out), OW_LOGIC_OK, "minimum status");
    check(out, 3.0, "minimum");
    status(ow_logic_maximum(3.0, 8.0, &out), OW_LOGIC_OK, "maximum status");
    check(out, 8.0, "maximum");
    status(ow_logic_power(2.0, 10.0, &out), OW_LOGIC_OK, "power status");
    check(out, 1024.0, "power");
    status(ow_logic_clamp(12.0, 0.0, 10.0, &out), OW_LOGIC_OK, "clamp status");
    check(out, 10.0, "clamp");
    status(ow_logic_square_root(81.0, &out), OW_LOGIC_OK, "sqrt status");
    check(out, 9.0, "sqrt");
    status(ow_logic_gcd(12.0, 18.0, &out), OW_LOGIC_OK, "gcd status");
    check(out, 6.0, "gcd");
    status(ow_logic_lcm(4.0, 6.0, &out), OW_LOGIC_OK, "lcm status");
    check(out, 12.0, "lcm");

    /* Errors, not silent NaN. */
    status(ow_logic_divide(1.0, 0.0, &out), OW_LOGIC_DIVISION_BY_ZERO, "divide by zero");
    status(ow_logic_remainder(1.0, 0.0, &out), OW_LOGIC_DIVISION_BY_ZERO, "remainder by zero");
    status(ow_logic_multiply(1.0e308, 10.0, &out), OW_LOGIC_OUT_OF_RANGE, "overflow");
    status(ow_logic_gcd(1.5, 2.0, &out), OW_LOGIC_OUT_OF_RANGE, "gcd of a fraction");
    status(ow_logic_gcd(NAN, 2.0, &out), OW_LOGIC_OUT_OF_RANGE, "gcd of NaN");
    status(ow_logic_square_root(-1.0, &out), OW_LOGIC_OUT_OF_RANGE, "sqrt of a negative number");

    if (ow_logic_compare(1.0, 2.0) != -1) {
        printf("FAIL compare less\n");
        failures++;
    }
    if (ow_logic_compare(2.0, 2.0) != 0) {
        printf("FAIL compare equal\n");
        failures++;
    }
    if (ow_logic_compare(3.0, 2.0) != 1) {
        printf("FAIL compare greater\n");
        failures++;
    }
    if (ow_logic_compare(NAN, 2.0) != 2) {
        printf("FAIL compare NaN\n");
        failures++;
    }

    if (failures > 0) {
        printf("%d C core checks failed\n", failures);
        return 1;
    }
    printf("C core OK\n");
    return 0;
}
EOF

cc=${CC:-cc}
command -v "$cc" >/dev/null 2>&1 || fail "no C compiler for the sanitizer run"
"$cc" -std=c99 -g -O1 -fno-omit-frame-pointer -I "$inc" \
  -fsanitize=address,undefined "$src" "$work/test_logic.c" -o "$work/test_logic" -lm ||
  fail "the sanitizer build failed"
ASAN_OPTIONS=detect_leaks=1 UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1 \
  "$work/test_logic" || fail "the C core tests failed under the sanitizers"

echo "OK C core: strict warnings and sanitizers"
