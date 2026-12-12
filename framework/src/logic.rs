use std::cmp::Ordering;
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

/// Run one numeric operation in the C logic core.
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
pub(crate) fn absolute(value: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_absolute(value, &mut result) };
    status_result(status, result)
}

/// Smaller of two numbers, from the C logic core.
pub(crate) fn minimum(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_minimum(left, right, &mut result) };
    status_result(status, result)
}

/// Larger of two numbers, from the C logic core.
pub(crate) fn maximum(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_maximum(left, right, &mut result) };
    status_result(status, result)
}

/// Base raised to an exponent, from the C logic core.
pub(crate) fn power(base: f64, exponent: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_power(base, exponent, &mut result) };
    status_result(status, result)
}

/// Value limited to a range, from the C logic core.
pub(crate) fn clamp(value: f64, minimum: f64, maximum: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_clamp(value, minimum, maximum, &mut result) };
    status_result(status, result)
}

/// Square root of a number, from the C logic core.
pub(crate) fn square_root(value: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_square_root(value, &mut result) };
    status_result(status, result)
}

/// Greatest common divisor of two non-negative integers, from the C logic core.
pub(crate) fn gcd(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_gcd(left, right, &mut result) };
    status_result(status, result)
}

/// Least common multiple of two non-negative integers, from the C logic core.
pub(crate) fn lcm(left: f64, right: f64) -> Result<f64, LogicError> {
    let mut result = 0.0;
    let status = unsafe { ow_logic_lcm(left, right, &mut result) };
    status_result(status, result)
}

fn status_result(status: c_int, result: f64) -> Result<f64, LogicError> {
    match status {
        0 => Ok(result),
        1 => Err(LogicError::DivisionByZero),
        _ => Err(LogicError::OutOfRange),
    }
}

/// Compare two numbers in the C logic core.
pub(crate) fn compare(left: f64, right: f64) -> Option<Ordering> {
    match unsafe { ow_logic_compare(left, right) } {
        -1 => Some(Ordering::Less),
        0 => Some(Ordering::Equal),
        1 => Some(Ordering::Greater),
        _ => None,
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
