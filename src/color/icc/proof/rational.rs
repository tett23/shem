//! Q32.32 powers with certified rounding (docs/adr/0086).

use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round, math};
use std::cmp::Ordering::{self, Equal, Greater, Less};

const LEADING: u128 = 1 << 127;

/// Exponent first so the normalised values compare in numerical order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Binary {
    exponent: i128,
    mantissa: u128,
}

impl Binary {
    const ONE: Self = Self {
        exponent: 0,
        mantissa: LEADING,
    };

    fn dyadic(numerator: u128, fractional_bits: i128) -> Self {
        let shift = numerator.leading_zeros();
        Self {
            exponent: i128::from(127 - shift) - fractional_bits,
            mantissa: numerator << shift,
        }
    }

    fn multiply(self, other: Self, up: bool) -> Self {
        let (high, low) = product(self.mantissa, other.mantissa);
        let mut exponent = self.exponent + other.exponent;
        let (mantissa, remainder) = if high >= LEADING {
            exponent += 1;
            (high, low != 0)
        } else {
            ((high << 1) | (low >> 127), low & (LEADING - 1) != 0)
        };
        if up && remainder {
            if let Some(rounded) = mantissa.checked_add(1) {
                return Self {
                    exponent,
                    mantissa: rounded,
                };
            }
            return Self {
                exponent: exponent + 1,
                mantissa: LEADING,
            };
        }
        Self { exponent, mantissa }
    }
}

/// A full 256-bit product using the native widening of 64-bit factors.
fn product(a: u128, b: u128) -> (u128, u128) {
    let a0 = u128::from(a as u64);
    let a1 = a >> 64;
    let b0 = u128::from(b as u64);
    let b1 = b >> 64;
    let p = a0 * b0;
    let q = a0 * b1;
    let r = a1 * b0;
    let middle = (p >> 64) + u128::from(q as u64) + u128::from(r as u64);
    let high = a1 * b1 + (q >> 64) + (r >> 64) + (middle >> 64);
    let low = (middle << 64) | u128::from(p as u64);
    (high, low)
}

#[derive(Clone, Copy)]
struct Interval {
    low: Binary,
    high: Binary,
}

impl Interval {
    fn exact(value: Binary) -> Self {
        Self {
            low: value,
            high: value,
        }
    }

    fn multiply(self, other: Self) -> Self {
        Self {
            low: self.low.multiply(other.low, false),
            high: self.high.multiply(other.high, true),
        }
    }
}

fn interval_power(mut base: Interval, mut exponent: u64) -> Interval {
    let mut p = Interval::exact(Binary::ONE);
    while exponent != 0 {
        if exponent & 1 != 0 {
            p = p.multiply(base);
        }
        exponent >>= 1;
        if exponent != 0 {
            base = base.multiply(base);
        }
    }
    p
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Compares two odd factors raised to coprime powers without factoring them.
/// If b^p = t^q, b is a perfect qth power and t a perfect pth power of its root.
fn same_odd_power(b: u128, p: i64, t: u128, q: u64) -> bool {
    if b == 1 || t == 1 || p < 0 {
        return b == 1 && t == 1;
    }
    let (mut low, mut high) = (2, b);
    while low <= high {
        let root = (low + high) / 2;
        match power_order(root, q, b) {
            Less => low = root + 1,
            Greater => high = root - 1,
            Equal => return power_order(root, p as u64, t) == Equal,
        }
    }
    false
}

fn power_order(base: u128, power: u64, limit: u128) -> Ordering {
    let mut result = 1u128;
    for _ in 0..power {
        match result.checked_mul(base) {
            Some(value) if value <= limit => result = value,
            _ => return Greater,
        }
    }
    result.cmp(&limit)
}

struct Power {
    base: u128,
    numerator: i64,
    denominator: u64,
    powered: Interval,
}

impl Power {
    /// Compares against the midpoint above the Q32.32 integer `raw`.
    fn compare(&self, raw: u64) -> Result<Ordering> {
        let threshold = 2 * u128::from(raw) + 1;
        let half = Interval::exact(Binary::dyadic(threshold, 33));
        let raised = interval_power(half, self.denominator);
        let (left, right) = if self.numerator > 0 {
            (self.powered, raised)
        } else {
            (Interval::exact(Binary::ONE), raised.multiply(self.powered))
        };
        if left.high < right.low {
            return Ok(Less);
        }
        if left.low > right.high {
            return Ok(Greater);
        }
        let trailing = self.base.trailing_zeros();
        let v2 = i128::from(trailing) - 32;
        if v2 * i128::from(self.numerator) == -33 * i128::from(self.denominator)
            && same_odd_power(
                self.base >> trailing,
                self.numerator,
                threshold,
                self.denominator,
            )
        {
            return Ok(Equal);
        }
        if left.high == right.low {
            return Ok(Less);
        }
        if left.low == right.high {
            return Ok(Greater);
        }
        Err(Error::new(
            "cannot resolve an ICC power at the rounding boundary",
        ))
    }

    fn below_midpoint(&self, raw: u64) -> Result<bool> {
        match self.compare(raw)? {
            Less => Ok(true),
            Greater => Ok(false),
            Equal => Ok(raw.is_multiple_of(2)),
        }
    }

    fn rounded(&self, limit: u64) -> Result<u64> {
        // The established fixed-point implementation only seeds the search.
        // The two bounds, or the bisection, determine the exact rounding.
        let guess = Fixed::from_wide(self.base as i128)
            .and_then(|base| {
                let exponent = div_round(
                    i128::from(self.numerator) << 32,
                    i128::from(self.denominator),
                );
                math::pow(base, Fixed::from_wide(exponent)?)
            })
            .ok()
            .map(|guess| guess.raw() as u64);
        least_below(guess, limit, |raw| self.below_midpoint(raw))
    }
}

/// The least value in `0..=limit` for which `below` holds, where `below`
/// holds for every greater value too (docs/adr/0141).
fn least_below(
    guess: Option<u64>,
    limit: u64,
    mut below: impl FnMut(u64) -> Result<bool>,
) -> Result<u64> {
    if let Some(guess) = guess.filter(|&guess| guess <= limit)
        && below(guess)?
    {
        if guess == 0 || !below(guess - 1)? {
            return Ok(guess);
        }
        // The estimate of a cube root is often one too high.
        if guess == 1 || !below(guess - 2)? {
            return Ok(guess - 1);
        }
    }
    let (mut low, mut high) = (0, limit + 1);
    while low < high {
        let mid = low + (high - low) / 2;
        if below(mid)? {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    (low <= limit).then_some(low).ok_or_else(Error::overflow)
}

/// Rounds a real rational power; a zero divisor or an uncertifiable boundary is
/// an error. The exponent is reduced before constructing the power comparison.
pub(in crate::color) fn pow(base: Fixed, p: i64, q: u64) -> Result<Fixed> {
    if q == 0 {
        return Err(Error::new("an ICC power has a zero exponent denominator"));
    }
    if p == 0 {
        return Ok(Fixed::ONE);
    }
    if base == Fixed::ZERO {
        return if p > 0 {
            Ok(Fixed::ZERO)
        } else {
            Err(Error::new("zero to a negative ICC power"))
        };
    }
    let common = gcd(p.unsigned_abs(), q);
    // ICC exponents occupy signed fixed point and the denominator is small.
    let numerator = (i128::from(p) / i128::from(common)) as i64;
    let denominator = q / common;
    let negative = base < Fixed::ZERO;
    if negative && denominator.is_multiple_of(2) {
        return Err(Error::new("a non-real ICC power"));
    }
    if numerator == 1 && denominator == 1 {
        return Ok(base);
    }
    let negative_result = negative && numerator % 2 != 0;
    let magnitude = u128::from(base.raw().unsigned_abs());
    let powered = interval_power(
        Interval::exact(Binary::dyadic(magnitude, 32)),
        numerator.unsigned_abs(),
    );
    let comparison = Power {
        base: magnitude,
        numerator,
        denominator,
        powered,
    };
    let limit = i64::MAX as u64 + u64::from(negative_result);
    let value = i128::from(comparison.rounded(limit)?);
    Fixed::from_wide(if negative_result { -value } else { value })
}

#[cfg(test)]
mod tests;
