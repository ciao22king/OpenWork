#ifndef OPENWORK_LOGIC_H
#define OPENWORK_LOGIC_H

/*
 * The numeric logic of the OpenWork runtime.
 *
 * Every function writes its result to `out` and reports what happened with
 * ow_logic_status. A non-finite result is reported as out of range.
 */

typedef enum ow_logic_status {
    OW_LOGIC_OK = 0,
    OW_LOGIC_DIVISION_BY_ZERO = 1,
    OW_LOGIC_OUT_OF_RANGE = 2
} ow_logic_status;

ow_logic_status ow_logic_add(double left, double right, double *out);
ow_logic_status ow_logic_subtract(double left, double right, double *out);
ow_logic_status ow_logic_multiply(double left, double right, double *out);
ow_logic_status ow_logic_divide(double left, double right, double *out);
ow_logic_status ow_logic_remainder(double left, double right, double *out);
ow_logic_status ow_logic_negate(double value, double *out);
ow_logic_status ow_logic_absolute(double value, double *out);
ow_logic_status ow_logic_minimum(double left, double right, double *out);
ow_logic_status ow_logic_maximum(double left, double right, double *out);
ow_logic_status ow_logic_power(double base, double exponent, double *out);
ow_logic_status ow_logic_clamp(double value, double minimum, double maximum, double *out);
ow_logic_status ow_logic_square_root(double value, double *out);
ow_logic_status ow_logic_gcd(double left, double right, double *out);
ow_logic_status ow_logic_lcm(double left, double right, double *out);

/* Returns -1 (less), 0 (equal), 1 (greater), or 2 when a value is NaN. */
int ow_logic_compare(double left, double right);

#endif
