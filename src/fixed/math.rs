//! Powers, exponentials, logarithms and trigonometric functions of
//! [`Fixed`] numbers, in integers only (docs/adr/0065).
//!
//! Each function computes in Q2.62 held in `i128`, whose error is far
//! below 2^-32, and rounds the result once to the nearest Q32.32 value,
//! ties to even. The color spaces and the PDF functions share them.

use super::{Fixed, round_shift};
use crate::error::{Error, Result};

/// The fraction bits of the inner precision.
const BITS: u32 = 62;
const ONE: i128 = 1 << BITS;
/// `ln 2 × 2^62`, rounded.
const LN2: i128 = 3_196_577_161_300_663_915;
/// `π / 180 × 2^62`, rounded.
const RADIANS_PER_DEGREE: i128 = 80_489_105_089_745_809;
/// `180 / π × 2^56`, rounded.
const DEGREES_PER_RADIAN: i128 = 4_128_596_020_240_314_225;
/// `1 / ln 10 × 2^62`, rounded.
const LOG10_E: i128 = 2_002_829_790_073_392_691;

/// The error of a function at a point where it has no value.
fn undefined(what: &str) -> Error {
    Error::new(format!("undefined result of {what}"))
}

/// A Q2.62 value rounded to Q32.32.
fn narrow(v: i128) -> Result<Fixed> {
    Fixed::from_wide(round_shift(v, BITS - 32))
}

/// `a × b` of two Q2.62 values.
fn mul(a: i128, b: i128) -> i128 {
    (a * b) >> BITS
}

/// `t / n` of a term of a series, which is within 2^62, and its small
/// divisor: the same quotient as in `i128`, whose division is much slower.
fn quotient(t: i128, n: i128) -> i128 {
    debug_assert!(t.abs() <= ONE && i64::try_from(n).is_ok());
    i128::from(t as i64 / n as i64)
}

/// The natural logarithm of a positive Q32.32 value, in Q2.62
/// (with an integer part up to 22 in magnitude).
fn ln_inner(raw: i64) -> i128 {
    debug_assert!(raw > 0);
    // raw = m × 2^(b − 62) with m in [2^62, 2^63), so x = m / 2^62 × 2^(b − 32).
    let b = 63 - raw.leading_zeros() as i32;
    let m = i128::from(raw) << (BITS as i32 - b);
    let k = i128::from(b - 32);
    // ln m = 2 atanh(s) with s = (m − 1) / (m + 1), below 1/3.
    let s = ((m - ONE) << BITS) / (m + ONE);
    let s2 = mul(s, s);
    let series = std::iter::successors(Some(s), |&t| (t != 0).then(|| mul(t, s2)))
        .zip((1i128..).step_by(2))
        .map(|(t, n)| quotient(t, n))
        .sum::<i128>();
    k * LN2 + 2 * series
}

/// `e^t` of a Q2.62 exponent as a Q32.32 value; an exponent below the
/// smallest value gives 0, one above the largest an overflow.
fn exp_inner(t: i128) -> Result<Fixed> {
    // t = k ln 2 + r with r in [0, ln 2).
    let k = t.div_euclid(LN2);
    let r = t.rem_euclid(LN2);
    if k > 31 {
        return Err(Error::overflow());
    }
    if k < -64 {
        return Ok(Fixed::ZERO);
    }
    let series = std::iter::successors(Some((ONE, 1i128)), |&(term, n)| {
        let next = quotient(mul(term, r), n);
        (next != 0).then_some((next, n + 1))
    })
    .map(|(term, _)| term)
    .sum::<i128>();
    // series × 2^k in units of 2^-32.
    let shift = 30 - k as i32;
    let v = if shift >= 0 {
        round_shift(series, shift as u32)
    } else {
        series << (-shift)
    };
    Fixed::from_wide(v)
}

/// `e^x`.
pub fn exp(x: Fixed) -> Result<Fixed> {
    exp_inner(i128::from(x.raw()) << (BITS - 32))
}

/// The natural logarithm; zero and negative numbers are errors.
pub fn ln(x: Fixed) -> Result<Fixed> {
    if x <= Fixed::ZERO {
        return Err(undefined("ln"));
    }
    narrow(ln_inner(x.raw()))
}

/// The logarithm of base 10; zero and negative numbers are errors.
pub fn log10(x: Fixed) -> Result<Fixed> {
    if x <= Fixed::ZERO {
        return Err(undefined("log"));
    }
    // ln x reaches 2^66.5 in Q2.62, so it loses 4 bits before the product.
    narrow(((ln_inner(x.raw()) >> 4) * LOG10_E) >> (BITS - 4))
}

/// Whether the value is an integer.
fn is_integer(x: Fixed) -> bool {
    x.raw() & 0xffff_ffff == 0
}

/// `x^y`: `0^y` is 0 for a positive `y`, and a negative `x` takes an
/// integer `y` only. `0` to a negative power is an error.
pub fn pow(x: Fixed, y: Fixed) -> Result<Fixed> {
    if y == Fixed::ZERO {
        return Ok(Fixed::ONE);
    }
    if y == Fixed::ONE {
        return Ok(x);
    }
    if x == Fixed::ZERO {
        return if y > Fixed::ZERO {
            Ok(Fixed::ZERO)
        } else {
            Err(undefined("a power"))
        };
    }
    if x < Fixed::ZERO && !is_integer(y) {
        return Err(undefined("a power"));
    }
    let negative = x < Fixed::ZERO && (y.raw() >> 32) & 1 == 1;
    let magnitude = x.abs()?;
    let t = i128::from(y.raw())
        .checked_mul(ln_inner(magnitude.raw()))
        .map(|v| v >> 32);
    let t = match t {
        Some(t) => t,
        None if (y > Fixed::ZERO) == (magnitude > Fixed::ONE) => return Err(Error::overflow()),
        None => return Ok(Fixed::ZERO),
    };
    let v = exp_inner(t)?;
    if negative { v.checked_neg() } else { Ok(v) }
}

/// The square root, rounded to the nearest; a negative number is an error.
pub fn sqrt(x: Fixed) -> Result<Fixed> {
    let v = u128::try_from(x.raw()).map_err(|_| undefined("sqrt"))? << 32;
    let q = v.isqrt();
    // (q + 1/2)^2 = q^2 + q + 1/4, and v is an integer.
    let q = if v - q * q > q { q + 1 } else { q };
    Fixed::from_wide(q as i128)
}

/// 360 degrees in Q32.32.
const FULL_TURN: i64 = 360 << 32;

/// The sine and the cosine of an angle of `[0, 45]` degrees, in Q2.62.
fn sin_cos_octant(degrees: i64) -> (i128, i128) {
    let x = (i128::from(degrees) * RADIANS_PER_DEGREE) >> 32;
    let x2 = mul(x, x);
    let series = |first: i128, n0: i128| {
        std::iter::successors(Some((first, n0)), |&(term, n)| {
            let next = -mul(term, x2) / ((n + 1) * (n + 2));
            (next != 0).then_some((next, n + 2))
        })
        .map(|(term, _)| term)
        .sum::<i128>()
    };
    (series(x, 1), series(ONE, 0))
}

/// The sine of an angle in degrees, of `[0, 90]` in Q32.32, in Q2.62.
fn sin_quadrant(degrees: i64) -> i128 {
    let half = 45i64 << 32;
    if degrees <= half {
        sin_cos_octant(degrees).0
    } else {
        sin_cos_octant((90i64 << 32) - degrees).1
    }
}

/// The sine of an angle in degrees.
pub fn sin_degrees(x: Fixed) -> Result<Fixed> {
    let a = x.raw().rem_euclid(FULL_TURN);
    let (a, sign) = if a >= 180 << 32 {
        (a - (180 << 32), -1)
    } else {
        (a, 1)
    };
    let a = if a > 90 << 32 { (180 << 32) - a } else { a };
    narrow(sign * sin_quadrant(a))
}

/// The cosine of an angle in degrees.
pub fn cos_degrees(x: Fixed) -> Result<Fixed> {
    sin_degrees(Fixed::from_raw(
        (x.raw().rem_euclid(FULL_TURN) + (90 << 32)) % FULL_TURN,
    ))
}

/// The arctangent of `t` of `[0, 1]` in Q2.62, in radians in Q2.62.
fn atan_unit(t: i128) -> i128 {
    // Halving the angle twice, by atan t = 2 atan(t / (1 + √(1 + t²))),
    // brings t below tan(π/16).
    let halve = |t: i128| {
        let root = ((ONE + mul(t, t)) as u128) << BITS;
        (t << BITS) / (ONE + root.isqrt() as i128)
    };
    let z = halve(halve(t));
    let z2 = mul(z, z);
    let series = std::iter::successors(Some(z), |&term| {
        let next = -mul(term, z2);
        (next != 0).then_some(next)
    })
    .zip((1i128..).step_by(2))
    .map(|(term, n)| term / n)
    .sum::<i128>();
    4 * series
}

/// The angle in degrees, in `[0, 360)`, whose tangent is `num / den`:
/// PostScript's `atan`. Both zero is an error.
pub fn atan_degrees(num: Fixed, den: Fixed) -> Result<Fixed> {
    if num == Fixed::ZERO && den == Fixed::ZERO {
        return Err(undefined("atan"));
    }
    let (ay, ax) = (
        i128::from(num.raw().unsigned_abs()),
        i128::from(den.raw().unsigned_abs()),
    );
    let degrees = |radians: i128| (radians * DEGREES_PER_RADIAN) >> 56;
    let right = 90 * ONE;
    // The angle in [0, 90] of (ax, ay).
    let base = if ay <= ax {
        degrees(atan_unit((ay << BITS) / ax))
    } else {
        right - degrees(atan_unit((ax << BITS) / ay))
    };
    let angle = match (den < Fixed::ZERO, num < Fixed::ZERO) {
        (false, false) => base,
        (true, false) => 2 * right - base,
        (true, true) => 2 * right + base,
        (false, true) => (4 * right - base) % (4 * right),
    };
    narrow(angle)
}

#[cfg(test)]
mod tests;
