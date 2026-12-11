#include "logic.h"

#include <math.h>

static ow_logic_status finish(double value, double *out) {
    if (!isfinite(value)) {
        return OW_LOGIC_OUT_OF_RANGE;
    }
    *out = value;
    return OW_LOGIC_OK;
}

ow_logic_status ow_logic_add(double left, double right, double *out) {
    return finish(left + right, out);
}

ow_logic_status ow_logic_subtract(double left, double right, double *out) {
    return finish(left - right, out);
}

ow_logic_status ow_logic_multiply(double left, double right, double *out) {
    return finish(left * right, out);
}

ow_logic_status ow_logic_divide(double left, double right, double *out) {
    if (right == 0.0) {
        return OW_LOGIC_DIVISION_BY_ZERO;
    }
    return finish(left / right, out);
}

ow_logic_status ow_logic_remainder(double left, double right, double *out) {
    if (right == 0.0) {
        return OW_LOGIC_DIVISION_BY_ZERO;
    }
    return finish(fmod(left, right), out);
}

ow_logic_status ow_logic_negate(double value, double *out) {
    return finish(-value, out);
}

ow_logic_status ow_logic_absolute(double value, double *out) {
    return finish(fabs(value), out);
}

ow_logic_status ow_logic_minimum(double left, double right, double *out) {
    return finish(fmin(left, right), out);
}

ow_logic_status ow_logic_maximum(double left, double right, double *out) {
    return finish(fmax(left, right), out);
}

ow_logic_status ow_logic_power(double base, double exponent, double *out) {
    if (base == 0.0 && exponent < 0.0) {
        return OW_LOGIC_DIVISION_BY_ZERO;
    }
    return finish(pow(base, exponent), out);
}

ow_logic_status ow_logic_clamp(double value, double minimum, double maximum, double *out) {
    if (minimum > maximum) {
        return OW_LOGIC_OUT_OF_RANGE;
    }
    return finish(fmin(fmax(value, minimum), maximum), out);
}

ow_logic_status ow_logic_square_root(double value, double *out) {
    if (value < 0.0) {
        return OW_LOGIC_OUT_OF_RANGE;
    }
    return finish(sqrt(value), out);
}

int ow_logic_compare(double left, double right) {
    if (isnan(left) || isnan(right)) {
        return 2;
    }
    if (left < right) {
        return -1;
    }
    if (left > right) {
        return 1;
    }
    return 0;
}
