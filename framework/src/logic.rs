use std::cmp::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::os::raw::{c_double, c_int};

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Negate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicError {
    DivisionByZero,
    OutOfRange,
}

#[cfg(not(target_arch = "wasm32"))]
extern "C" {
    fn ow_logic_add(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_subtract(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_multiply(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_divide(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_remainder(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_negate(value: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_absolute(value: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_minimum(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_maximum(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_power(base: c_double, exponent: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_clamp(
        value: c_double,
        minimum: c_double,
        maximum: c_double,
        out: *mut c_double,
    ) -> c_int;
    fn ow_logic_square_root(value: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_gcd(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_lcm(left: c_double, right: c_double, out: *mut c_double) -> c_int;
    fn ow_logic_compare(left: c_double, right: c_double) -> c_int;
}

/// Run one numeric operation in the C logic core. On wasm32 (the
/// web playground, where there is no C library) the pure-Rust
/// implementation at the bottom of this file is used instead, with
/// exactly the same semantics and error cases.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn apply(operation: Operation, left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe {
        match operation {
            Operation::Add => ow_logic_add(left, right, &mut result),
            Operation::Subtract => ow_logic_subtract(left, right, &mut result),
            Operation::Multiply => ow_logic_multiply(left, right, &mut result),
            Operation::Divide => ow_logic_divide(left, right, &mut result),
            Operation::Remainder => ow_logic_remainder(left, right, &mut result),
            Operation::Negate => ow_logic_negate(left, &mut result),
        }
    };
    status_result(status, result)
}

/// Absolute value of a number, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn absolute(value: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_absolute(value, &mut result) };
    status_result(status, result)
}

/// Smaller of two numbers, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn minimum(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_minimum(left, right, &mut result) };
    status_result(status, result)
}

/// Larger of two numbers, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn maximum(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_maximum(left, right, &mut result) };
    status_result(status, result)
}

/// Base raised to an exponent, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn power(base: f64, exponent: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_power(base, exponent, &mut result) };
    status_result(status, result)
}

/// Value limited to a range, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn clamp(value: f64, minimum: f64, maximum: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_clamp(value, minimum, maximum, &mut result) };
    status_result(status, result)
}

/// Square root of a number, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn square_root(value: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_square_root(value, &mut result) };
    status_result(status, result)
}

/// Greatest common divisor of two non-negative integers, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn gcd(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_gcd(left, right, &mut result) };
    status_result(status, result)
}

/// Least common multiple of two non-negative integers, from the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn lcm(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_lcm(left, right, &mut result) };
    status_result(status, result)
}

#[cfg(not(target_arch = "wasm32"))]
fn status_result(status: c_int, result: f64) -> Result<f64, LogicError> {
    match status {
        0 => Ok(result),
        1 => Err(LogicError::DivisionByZero),
        _ => Err(LogicError::OutOfRange),
    }
}

/// Compare two numbers in the C logic core.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn compare(left: f64, right: f64) -> Option<Ordering> {
    match unsafe { ow_logic_compare(left, right) } {
        -1 => Some(Ordering::Less),
        0 => Some(Ordering::Equal),
        1 => Some(Ordering::Greater),
        _ => None,
    }
}

/* ------------------------------------------------------------------ */
/* Pure-Rust logic core for wasm32 (web playground)                   */
/*                                                                    */
/* Mirrors c/logic.c operation for operation: non-finite results are */
/* OutOfRange, division/remainder by zero and 0 to a negative power  */
/* are DivisionByZero, gcd/lcm accept only non-negative integers     */
/* below 2^63. The native build keeps using the C core; the unit     */
/* tests below run against whichever implementation is compiled.     */
/* ------------------------------------------------------------------ */

#[cfg(target_arch = "wasm32")]
fn finish(value: f64) -> Result<f64, LogicError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(LogicError::OutOfRange)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn apply(operation: Operation, left: f64, right: f64) -> Result<f64, LogicError> {
    match operation {
        Operation::Add => finish(left + right),
        Operation::Subtract => finish(left - right),
        Operation::Multiply => finish(left * right),
        Operation::Divide => {
            if right == 0.0 {
                Err(LogicError::DivisionByZero)
            } else {
                finish(left / right)
            }
        }
        Operation::Remainder => {
            if right == 0.0 {
                Err(LogicError::DivisionByZero)
            } else {
                finish(left % right)
            }
        }
        Operation::Negate => finish(-left),
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn absolute(value: f64) -> Result<f64, LogicError> {
    finish(value.abs())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn minimum(left: f64, right: f64) -> Result<f64, LogicError> {
    finish(left.min(right))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn maximum(left: f64, right: f64) -> Result<f64, LogicError> {
    finish(left.max(right))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn power(base: f64, exponent: f64) -> Result<f64, LogicError> {
    if base == 0.0 && exponent < 0.0 {
        return Err(LogicError::DivisionByZero);
    }
    finish(base.powf(exponent))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn clamp(value: f64, minimum: f64, maximum: f64) -> Result<f64, LogicError> {
    if minimum > maximum {
        return Err(LogicError::OutOfRange);
    }
    finish(value.max(minimum).min(maximum))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn square_root(value: f64) -> Result<f64, LogicError> {
    if value < 0.0 {
        return Err(LogicError::OutOfRange);
    }
    finish(value.sqrt())
}

#[cfg(target_arch = "wasm32")]
fn as_integer(value: f64) -> Option<i64> {
    // 2^63 is the first double that is too large for an i64.
    if !(value >= 0.0) || value >= 9_223_372_036_854_775_808.0 || value.fract() != 0.0 {
        None
    } else {
        Some(value as i64)
    }
}

#[cfg(target_arch = "wasm32")]
fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let temp = b;
        b = a % b;
        a = temp;
    }
    a
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn gcd(left: f64, right: f64) -> Result<f64, LogicError> {
    let a = as_integer(left).ok_or(LogicError::OutOfRange)?;
    let b = as_integer(right).ok_or(LogicError::OutOfRange)?;
    finish(gcd_i64(a, b) as f64)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn lcm(left: f64, right: f64) -> Result<f64, LogicError> {
    let a = as_integer(left).ok_or(LogicError::OutOfRange)?;
    let b = as_integer(right).ok_or(LogicError::OutOfRange)?;
    if a == 0 || b == 0 {
        return finish(0.0);
    }
    let g = gcd_i64(a, b);
    if a / g > i64::MAX / b {
        return Err(LogicError::OutOfRange);
    }
    finish(((a / g) * b) as f64)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn compare(left: f64, right: f64) -> Option<Ordering> {
    if left.is_nan() || right.is_nan() {
        None
    } else if left < right {
        Some(Ordering::Less)
    } else if left > right {
        Some(Ordering::Greater)
    } else {
        Some(Ordering::Equal)
    }
}

#[cfg(test)]
mod tests {
    use super::{absolute, apply, compare, gcd, lcm, maximum, minimum, LogicError, Operation};
    use std::cmp::Ordering;

    #[test]
    fn does_arithmetic_in_c() {
        assert_eq!(apply(Operation::Add, 2.0, 3.0), Ok(5.0));
        assert_eq!(apply(Operation::Subtract, 2.0, 3.0), Ok(-1.0));
        assert_eq!(apply(Operation::Multiply, 2.0, 3.0), Ok(6.0));
        assert_eq!(apply(Operation::Divide, 6.0, 2.0), Ok(3.0));
        assert_eq!(apply(Operation::Remainder, 7.0, 4.0), Ok(3.0));
        assert_eq!(apply(Operation::Negate, 4.0, 0.0), Ok(-4.0));
    }

    #[test]
    fn reports_division_by_zero_and_overflow() {
        assert_eq!(
            apply(Operation::Divide, 1.0, 0.0),
            Err(LogicError::DivisionByZero)
        );
        assert_eq!(
            apply(Operation::Remainder, 1.0, 0.0),
            Err(LogicError::DivisionByZero)
        );
        assert_eq!(
            apply(Operation::Multiply, f64::MAX, 2.0),
            Err(LogicError::OutOfRange)
        );
    }

    #[test]
    fn rejects_integer_helpers_out_of_bounds() {
        // 2^63 is the first value that a `long long` cannot hold.
        assert_eq!(
            gcd(9_223_372_036_854_775_808.0, 2.0),
            Err(LogicError::OutOfRange)
        );
        assert_eq!(gcd(f64::NAN, 2.0), Err(LogicError::OutOfRange));
        assert_eq!(gcd(1.5, 2.0), Err(LogicError::OutOfRange));
        assert_eq!(
            lcm(9_007_199_254_740_992.0, 9_007_199_254_740_991.0),
            Err(LogicError::OutOfRange)
        );
        assert_eq!(gcd(12.0, 18.0), Ok(6.0));
        assert_eq!(lcm(4.0, 6.0), Ok(12.0));
    }

    #[test]
    fn takes_absolute_value_and_limits_in_c() {
        assert_eq!(absolute(-4.5), Ok(4.5));
        assert_eq!(absolute(4.5), Ok(4.5));
        assert_eq!(minimum(3.0, 8.0), Ok(3.0));
        assert_eq!(maximum(3.0, 8.0), Ok(8.0));
    }

    #[test]
    fn compares_numbers_in_c() {
        assert_eq!(compare(1.0, 2.0), Some(Ordering::Less));
        assert_eq!(compare(2.0, 2.0), Some(Ordering::Equal));
        assert_eq!(compare(3.0, 2.0), Some(Ordering::Greater));
        assert_eq!(compare(f64::NAN, 2.0), None);
    }
}
