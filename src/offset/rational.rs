use std::cmp::Ordering;

use crate::error::{Error, Result};

/// A reduced signed fraction with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rational {
    numerator: i128,
    denominator: i128,
}

impl Rational {
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: 1,
    };

    pub fn new(numerator: i64, denominator: i64) -> Result<Self> {
        Self::from_wide(i128::from(numerator), i128::from(denominator))
    }

    pub fn components(self) -> [i128; 2] {
        [self.numerator, self.denominator]
    }

    pub(super) fn from_wide(numerator: i128, denominator: i128) -> Result<Self> {
        if denominator <= 0 {
            return Err(Error::new("a rational denominator must be positive"));
        }
        let common = gcd(numerator.unsigned_abs(), denominator as u128) as i128;
        Ok(Self {
            numerator: numerator / common,
            denominator: denominator / common,
        })
    }

    pub(super) fn times_factor(self, numerator: i128, denominator: i128) -> Result<Self> {
        let left = gcd(self.numerator.unsigned_abs(), denominator as u128) as i128;
        let right = gcd(self.denominator as u128, numerator.unsigned_abs()) as i128;
        let n = (self.numerator / left)
            .checked_mul(numerator / right)
            .ok_or_else(Error::overflow)?;
        let d = (self.denominator / right)
            .checked_mul(denominator / left)
            .ok_or_else(Error::overflow)?;
        Self::from_wide(n, d)
    }

    pub(super) fn square(self) -> Result<Self> {
        self.times_factor(self.numerator, self.denominator)
    }

    pub(super) fn abs(self) -> Result<Self> {
        let numerator = self.numerator.checked_abs().ok_or_else(Error::overflow)?;
        Ok(Self { numerator, ..self })
    }

    pub(super) fn add(self, other: Self) -> Result<Self> {
        self.combine(other, i128::checked_add)
    }

    pub(super) fn subtract(self, other: Self) -> Result<Self> {
        self.combine(other, i128::checked_sub)
    }

    fn combine(self, other: Self, combine: fn(i128, i128) -> Option<i128>) -> Result<Self> {
        let common = gcd(self.denominator as u128, other.denominator as u128) as i128;
        let a = other.denominator / common;
        let b = self.denominator / common;
        let lhs = self.numerator.checked_mul(a).ok_or_else(Error::overflow)?;
        let rhs = other.numerator.checked_mul(b).ok_or_else(Error::overflow)?;
        let numerator = combine(lhs, rhs).ok_or_else(Error::overflow)?;
        let denominator = a
            .checked_mul(self.denominator)
            .ok_or_else(Error::overflow)?;
        Self::from_wide(numerator, denominator)
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        match self.numerator.signum().cmp(&other.numerator.signum()) {
            Ordering::Equal => {
                let order = cmp_unsigned(
                    self.numerator.unsigned_abs(),
                    self.denominator as u128,
                    other.numerator.unsigned_abs(),
                    other.denominator as u128,
                );
                if self.numerator < 0 {
                    order.reverse()
                } else {
                    order
                }
            }
            order => order,
        }
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compare the continued fractions instead of multiplying denominators.
fn cmp_unsigned(mut n: u128, mut d: u128, mut m: u128, mut e: u128) -> Ordering {
    let mut reversed = false;
    loop {
        let order = (n / d).cmp(&(m / e));
        let (r, s) = (n % d, m % e);
        if order != Ordering::Equal || r == 0 || s == 0 {
            let result = order.then_with(|| (r != 0).cmp(&(s != 0)));
            return if reversed { result.reverse() } else { result };
        }
        (n, d, m, e) = (d, r, e, s);
        reversed = !reversed;
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
