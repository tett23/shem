use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round, math::atan_degrees};

/// An integer lattice, phase and ruling multiplier for Rational Tangent screening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub p: u32,
    pub q: i32,
    pub m: u32,
    pub dx: i64,
    pub dy: i64,
}

#[derive(Debug)]
pub struct ScreenCell {
    screen: Screen,
    /// Lexicographically ordered residues with their assigned ranks.
    ranks: Vec<((i128, i128), usize)>,
}

impl Screen {
    pub fn compile(self) -> Result<ScreenCell> {
        if self.p == 0 || self.m == 0 {
            return Err(Error::new("screen p and m must be positive"));
        }
        let (p, q, m) = (i128::from(self.p), i128::from(self.q), i128::from(self.m));
        let n = p * p + q * q;
        let size = usize::try_from(n).map_err(|_| Error::overflow())?;
        let mut points = Vec::new();
        points
            .try_reserve_exact(size)
            .map_err(|_| Error::new("screen cell is too large"))?;
        // Scan the bounding rectangle and keep the integer points belonging
        // to the half-open fundamental parallelogram in inverse coordinates.
        for y in q.min(0)..=p + q.max(0) {
            for x in (-q).min(0)..=p + (-q).max(0) {
                let u = p * x + q * y;
                let v = -q * x + p * y;
                if (0..n).contains(&u) && (0..n).contains(&v) {
                    points.push(((u, v), 0));
                }
            }
        }
        debug_assert_eq!(points.len(), size);
        let r = |t: i128| (2 * (m * t).rem_euclid(n) - n).unsigned_abs();
        // (u,v) identifies a unique point in the fundamental region, so the
        // final y and x tie-breakers cannot change this order.
        points.sort_unstable_by_key(|&((u, v), _)| {
            let (ru, rv) = (r(u), r(v));
            (ru * ru + rv * rv, u, v)
        });
        for (rank, (_, value)) in points.iter_mut().enumerate() {
            *value = rank;
        }
        points.sort_unstable_by_key(|&(residues, _)| residues);
        Ok(ScreenCell {
            screen: self,
            ranks: points,
        })
    }

    /// The effective angle in degrees and ruling in lines per inch.
    /// These display values are independent of the integer pixel decisions.
    pub fn measurements(self, dpi: u32) -> Result<(Fixed, Fixed)> {
        if self.p == 0 || self.m == 0 || dpi == 0 {
            return Err(Error::new("screen p, m and dpi must be positive"));
        }
        let (p, q) = (i64::from(self.p), i64::from(self.q));
        // Scale both terms by one half to represent the largest p exactly.
        let mut angle = atan_degrees(Fixed::from_raw(q << 31), Fixed::from_raw(p << 31))?;
        if q < 0 && angle > Fixed::from_int(180)? {
            angle = angle.checked_sub(Fixed::from_int(360)?)?;
        }
        // The lattice length in units of 2^-31, with enough headroom for
        // every u32 p and i32 q before taking the square root.
        let norm = (i128::from(p) * i128::from(p) + i128::from(q) * i128::from(q)) as u128;
        let length = (norm << 62).isqrt() as i128;
        let ruling = Fixed::from_wide(div_round(
            (i128::from(dpi) * i128::from(self.m)) << 63,
            length,
        ))?;
        Ok((angle, ruling))
    }
}

impl ScreenCell {
    /// The rank at integer page coordinates, with the configured phase.
    pub fn rank(&self, x: i64, y: i64) -> usize {
        let Screen { p, q, dx, dy, .. } = self.screen;
        let (p, q) = (i128::from(p), i128::from(q));
        let (x, y) = (
            i128::from(x) + i128::from(dx),
            i128::from(y) + i128::from(dy),
        );
        let n = self.ranks.len() as i128;
        let residues = (
            (p * x + q * y).rem_euclid(n),
            (-q * x + p * y).rem_euclid(n),
        );
        let index = self
            .ranks
            .binary_search_by_key(&residues, |&(key, _)| key)
            .expect("each lattice residue has one representative");
        self.ranks[index].1
    }

    pub fn ink(&self, x: i64, y: i64, contone: u16) -> bool {
        let samples = self.ranks.len() as u128;
        // The odd denominator makes an exact half impossible.
        let threshold = (u128::from(contone) * samples + 32767) / 65535;
        (self.rank(x, y) as u128) < threshold
    }
}
