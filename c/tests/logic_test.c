/*
 * Tests for the numeric logic core.
 *
 * Run with gcc or clang, and with -fsanitize=address,undefined, so a wrong
 * pointer or an undefined operation fails the build (see
 * scripts/ci-c-core.sh).
 */
#include <assert.h>
#include <math.h>
#include <stdio.h>

#include "logic.h"

static void near(double got, double want, const char *what) {
    if (fabs(got - want) > 1e-9) {
        fprintf(stderr, "%s: got %.17g, want %.17g\n", what, got, want);
        assert(0);
    }
}

static void status(ow_logic_status got, ow_logic_status want, const char *what) {
    if (got != want) {
        fprintf(stderr, "%s: got status %d, want %d\n", what, (int)got, (int)want);
        assert(0);
    }
}

int main(void) {
    double out = 0.0;

    status(ow_logic_add(2, 3, &out), OW_LOGIC_OK, "add");
    near(out, 5, "add");
    status(ow_logic_subtract(2, 3, &out), OW_LOGIC_OK, "subtract");
    near(out, -1, "subtract");
    status(ow_logic_multiply(4, 2.5, &out), OW_LOGIC_OK, "multiply");
    near(out, 10, "multiply");

    status(ow_logic_divide(7, 2, &out), OW_LOGIC_OK, "divide");
    near(out, 3.5, "divide");
    status(ow_logic_divide(1, 0, &out), OW_LOGIC_DIVISION_BY_ZERO, "divide by zero");

    status(ow_logic_remainder(7, 2, &out), OW_LOGIC_OK, "remainder");
    near(out, 1, "remainder");
    status(ow_logic_remainder(1, 0, &out), OW_LOGIC_DIVISION_BY_ZERO, "remainder by zero");

    status(ow_logic_negate(3, &out), OW_LOGIC_OK, "negate");
    near(out, -3, "negate");
    status(ow_logic_absolute(-3, &out), OW_LOGIC_OK, "absolute");
    near(out, 3, "absolute");

    status(ow_logic_minimum(2, 3, &out), OW_LOGIC_OK, "minimum");
    near(out, 2, "minimum");
    status(ow_logic_maximum(2, 3, &out), OW_LOGIC_OK, "maximum");
    near(out, 3, "maximum");

    status(ow_logic_power(2, 10, &out), OW_LOGIC_OK, "power");
    near(out, 1024, "power");
    status(ow_logic_power(0, -1, &out), OW_LOGIC_DIVISION_BY_ZERO, "power of zero");

    status(ow_logic_clamp(5, 0, 4, &out), OW_LOGIC_OK, "clamp");
    near(out, 4, "clamp");
    status(ow_logic_clamp(1, 4, 0, &out), OW_LOGIC_OUT_OF_RANGE, "clamp with an empty range");

    status(ow_logic_square_root(9, &out), OW_LOGIC_OK, "square root");
    near(out, 3, "square root");
    status(ow_logic_square_root(-1, &out), OW_LOGIC_OUT_OF_RANGE, "square root of a negative");

    status(ow_logic_gcd(12, 18, &out), OW_LOGIC_OK, "gcd");
    near(out, 6, "gcd");
    status(ow_logic_lcm(4, 6, &out), OW_LOGIC_OK, "lcm");
    near(out, 12, "lcm");
    status(ow_logic_lcm(0, 6, &out), OW_LOGIC_OK, "lcm with zero");
    near(out, 0, "lcm with zero");
    status(ow_logic_gcd(1.5, 2, &out), OW_LOGIC_OUT_OF_RANGE, "gcd of a fraction");

    /* A result that is not finite is out of range, not an infinity. */
    status(ow_logic_add(1e308, 1e308, &out), OW_LOGIC_OUT_OF_RANGE, "overflow");
    status(ow_logic_multiply(0, INFINITY, &out), OW_LOGIC_OUT_OF_RANGE, "not a number");

    assert(ow_logic_compare(1, 2) == -1);
    assert(ow_logic_compare(2, 2) == 0);
    assert(ow_logic_compare(3, 2) == 1);
    assert(ow_logic_compare(NAN, 2) == 2);

    puts("logic core OK");
    return 0;
}
