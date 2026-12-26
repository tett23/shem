//! Bounds of [`Fixed`] values: what a computation of one value gives for
//! every value of a range.
//!
//! An operation of [`Fixed`] rounds the exact result once, and rounding
//! keeps the order, so that a monotone operation takes its extremes at the
//! ends of a range. Bounds that exist also show that no value of the range
//! is an error: an operation overflows at an end if it does anywhere.

use super::{Fixed, math};
use crate::error::Result;

/// The least and the greatest value of a range, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub lo: Fixed,
    pub hi: Fixed,
}

impl Bounds {
    pub const UNIT: Bounds = Bounds {
        lo: Fixed::ZERO,
        hi: Fixed::ONE,
    };

    /// The bounds between two values in either order.
    pub fn new(a: Fixed, b: Fixed) -> Bounds {
        Bounds {
            lo: a.min(b),
            hi: a.max(b),
        }
    }

    pub fn point(v: Fixed) -> Bounds {
        Bounds { lo: v, hi: v }
    }

    /// The bounds of both.
    pub fn hull(self, o: Bounds) -> Bounds {
        Bounds {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }

    /// The part within `[lo, hi]`, if any.
    pub fn within(self, lo: Fixed, hi: Fixed) -> Option<Bounds> {
        let part = Bounds {
            lo: self.lo.max(lo),
            hi: self.hi.min(hi),
        };
        (part.lo <= part.hi).then_some(part)
    }

    /// The bounds of the values clamped to `[lo, hi]`.
    pub fn clamp(self, lo: Fixed, hi: Fixed) -> Bounds {
        Bounds {
            lo: self.lo.clamp(lo, hi),
            hi: self.hi.clamp(lo, hi),
        }
    }

    /// The bounds of `f`, which is monotone, rising or falling; none if it
    /// is an error at an end.
    pub fn map(self, f: impl Fn(Fixed) -> Result<Fixed>) -> Option<Bounds> {
        let lo = f(self.lo).ok()?;
        let hi = if self.lo == self.hi {
            lo
        } else {
            f(self.hi).ok()?
        };
        Some(Bounds::new(lo, hi))
    }

    /// The bounds of the sum of two values.
    pub fn plus(self, o: Bounds) -> Option<Bounds> {
        Some(Bounds {
            lo: self.lo.checked_add(o.lo).ok()?,
            hi: self.hi.checked_add(o.hi).ok()?,
        })
    }

    /// The bounds of the difference of two values.
    pub fn minus(self, o: Bounds) -> Option<Bounds> {
        Some(Bounds {
            lo: self.lo.checked_sub(o.hi).ok()?,
            hi: self.hi.checked_sub(o.lo).ok()?,
        })
    }

    /// The bounds of values that are off by up to `units` of 2^-32.
    pub fn widen(self, units: i64) -> Option<Bounds> {
        Some(Bounds {
            lo: Fixed::from_raw(self.lo.raw().checked_sub(units)?),
            hi: Fixed::from_raw(self.hi.raw().checked_add(units)?),
        })
    }

    /// The bounds of [`math::pow`] of a base of 0 or more, for the powers
    /// from 0 to 64 that stay within 2; none for the others.
    ///
    /// `pow` is not exactly monotone. Its logarithm is off by less than
    /// 2^-54 and its exponential by less than 2^-56 of the value, so that
    /// before the rounding a power up to 2 of an exponent up to 64 is off by
    /// less than 2^-46: the rounded value is off by one unit at most.
    pub fn pow(self, exponent: Fixed) -> Option<Bounds> {
        const LARGEST: Fixed = Fixed::from_raw(64 << 32);
        const TWO: Fixed = Fixed::from_raw(2 << 32);
        if self.lo < Fixed::ZERO || !(Fixed::ZERO..=LARGEST).contains(&exponent) {
            return None;
        }
        if exponent == Fixed::ZERO || exponent == Fixed::ONE {
            return self.map(|x| math::pow(x, exponent));
        }
        let powers = self.map(|x| math::pow(x, exponent))?;
        if powers.hi > TWO {
            return None;
        }
        let wide = powers.widen(1)?;
        Some(Bounds {
            lo: wide.lo.max(Fixed::ZERO),
            hi: wide.hi,
        })
    }
}

#[cfg(test)]
mod tests;
