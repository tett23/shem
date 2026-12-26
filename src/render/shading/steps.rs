//! The points and the positions of the pixels along a row, by additions.
//!
//! The numerator of a coordinate rises by the same amount from one pixel to
//! the next. A quotient kept with its remainder follows it exactly, so that
//! each rounded value is that of its own division.

use super::{Inverse, ONE, Place, UserPoint, divide, raw_center, square};
use crate::error::{Error, Result};

/// `n × 2^32 / d` as the greatest integer below it and the remainder, which
/// is below `d`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Quotient {
    whole: i128,
    rest: u128,
}

impl Quotient {
    /// The quotient of `±magnitude × 2^32` by `d`, up to 2^127.
    fn new(negative: bool, magnitude: u128, d: u128) -> Option<Quotient> {
        let (whole, rest) = divide(magnitude, d)?;
        let whole = i128::try_from(whole).ok()?;
        Some(match (negative, rest) {
            (false, _) => Quotient { whole, rest },
            (true, 0) => Quotient {
                whole: -whole,
                rest,
            },
            (true, _) => Quotient {
                whole: -whole - 1,
                rest: d - rest,
            },
        })
    }

    fn of(n: i128, d: u128) -> Option<Quotient> {
        Quotient::new(n < 0, n.unsigned_abs(), d)
    }

    fn plus(self, o: Quotient, d: u128) -> Quotient {
        let rest = self.rest + o.rest;
        let carry = rest >= d;
        Quotient {
            whole: self.whole + o.whole + i128::from(carry),
            rest: if carry { rest - d } else { rest },
        }
    }

    /// The nearest integer, ties to even: the same for a number and its
    /// negative.
    fn rounded(self, d: u128) -> i128 {
        let half = self.rest.cmp(&(d - self.rest));
        self.whole + i128::from(half.is_gt() || (half.is_eq() && self.whole & 1 == 1))
    }
}

/// The points of the centers of the pixels of rows.
pub(super) struct Points<'a> {
    inverse: &'a Inverse,
    steps: [Quotient; 2],
}

/// The points of a row, from its first pixel.
pub(super) struct Row {
    d: u128,
    steps: [Quotient; 2],
    at: [Quotient; 2],
}

impl Inverse {
    /// A numerator over the determinant.
    fn quotient(&self, n: i128) -> Option<Quotient> {
        Quotient::new(
            (n < 0) != (self.det < 0),
            n.unsigned_abs(),
            self.det.unsigned_abs(),
        )
    }
}

impl<'a> Points<'a> {
    /// The points within the corners that the caller has checked. A step
    /// that does not fit is one between pixels that a canvas so narrow does
    /// not have.
    pub(super) fn new(inverse: &'a Inverse) -> Points<'a> {
        let [_, b, _, d, _, _] = inverse.coefficients;
        let steps = [d, -b].map(|step| inverse.quotient(step * ONE as i128).unwrap_or_default());
        Points { inverse, steps }
    }

    pub(super) fn row(&self, x: usize, y: usize) -> Result<Row> {
        let [u, v] = self
            .inverse
            .numerators(raw_center(x), raw_center(y))
            .map(|n| self.inverse.quotient(n?).ok_or_else(Error::overflow));
        Ok(Row {
            d: self.inverse.det.unsigned_abs(),
            steps: self.steps,
            at: [u?, v?],
        })
    }
}

impl Row {
    /// The point of the pixel, which moves to the next one.
    pub(super) fn next(&mut self) -> Result<UserPoint> {
        let [x, y] = self
            .at
            .map(|at| i64::try_from(at.rounded(self.d)).map_err(|_| Error::overflow()));
        self.at = [0, 1].map(|i| self.at[i].plus(self.steps[i], self.d));
        Ok((x?, y?))
    }
}

/// The positions of an axial shading at the points of a row.
pub(super) struct Axis {
    origin: UserPoint,
    delta: [i128; 2],
    length_squared: u128,
    /// The greatest integers below the steps of the coordinates. Between two
    /// pixels a rounded coordinate rises by its integer or, mostly, by one
    /// more at the most.
    steps: [i128; 2],
    /// The projection of the integers, and of one unit of each coordinate,
    /// with their quotients.
    base: (i128, Quotient),
    units: [(i128, Quotient); 2],
    at: Option<(UserPoint, i128, Quotient)>,
}

impl Axis {
    /// None if a projection may not fit within the corners.
    pub(super) fn new(
        points: &Points,
        corners: &[UserPoint; 4],
        origin: UserPoint,
        (dx, dy): UserPoint,
    ) -> Option<Axis> {
        let length_squared = square(dx) + square(dy);
        let delta = [dx, dy].map(i128::from);
        let fits = |a: i128, b: i128| {
            let product = |v: i128, d: i128| v.unsigned_abs().checked_mul(d.unsigned_abs());
            product(a, delta[0])
                .zip(product(b, delta[1]))
                .and_then(|(a, b)| a.checked_add(b))
                .is_some_and(|sum| sum < 1 << 125)
        };
        let steps = points.steps.map(|step| step.whole);
        let corner = |p: &UserPoint| {
            fits(
                i128::from(p.0) - i128::from(origin.0),
                i128::from(p.1) - i128::from(origin.1),
            )
        };
        if !corners.iter().all(corner) || !fits(steps[0], steps[1]) {
            return None;
        }
        let quotient = |n: i128| Some((n, Quotient::of(n, length_squared)?));
        Some(Axis {
            origin,
            delta,
            length_squared,
            steps,
            base: quotient(steps[0] * delta[0] + steps[1] * delta[1])?,
            units: [quotient(delta[0])?, quotient(delta[1])?],
            at: None,
        })
    }

    /// Forgets the pixel before, at the start of a row.
    pub(super) fn restart(&mut self) {
        self.at = None;
    }

    /// The place of the point of the next pixel of the row.
    pub(super) fn place(&mut self, point: UserPoint) -> Result<Place> {
        let d = self.length_squared;
        let stepped = self.at.and_then(|(before, n, at)| {
            let extra = [
                i128::from(point.0) - i128::from(before.0) - self.steps[0],
                i128::from(point.1) - i128::from(before.1) - self.steps[1],
            ];
            let add = |(n, at): (i128, Quotient), (step, by): (i128, Quotient)| {
                (n + step, at.plus(by, d))
            };
            extra.into_iter().zip(self.units).try_fold(
                add((n, at), self.base),
                |sum, (extra, unit)| match extra {
                    0 => Some(sum),
                    1 => Some(add(sum, unit)),
                    _ => None,
                },
            )
        });
        let (n, at) = match stepped {
            Some(at) => at,
            None => {
                let n = (i128::from(point.0) - i128::from(self.origin.0)) * self.delta[0]
                    + (i128::from(point.1) - i128::from(self.origin.1)) * self.delta[1];
                (n, Quotient::of(n, d).ok_or_else(Error::overflow)?)
            }
        };
        self.at = Some((point, n, at));
        Ok(if n < 0 {
            Place::Before
        } else if n as u128 > d {
            Place::After
        } else {
            Place::At(at.rounded(d) as u64)
        })
    }
}

#[cfg(test)]
mod tests;
