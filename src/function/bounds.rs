//! Bounds of the outputs of a function of one input over a range of it.

use super::{Function, Kind, Sampled, interpolate, position};
use crate::fixed::Fixed;
use crate::fixed::bounds::Bounds;

impl Function {
    /// The bounds of each output over `input`, for the functions of one
    /// input of types 0, 2 and 3; none for the others, and when an input
    /// may be an error.
    pub fn bounds(&self, input: Bounds) -> Option<Vec<Bounds>> {
        let [[d0, d1]] = self.domain[..] else {
            return None;
        };
        let x = input.clamp(d0, d1);
        let y = match &self.kind {
            Kind::Sampled(s) => s.bounds(x, [d0, d1], self.outputs())?,
            Kind::Exponential { c0, c1, n } => {
                let p = if *n == Fixed::ONE { x } else { x.pow(*n)? };
                c0.iter()
                    .zip(c1)
                    .map(|(&a, &b)| p.map(|p| a.checked_add(p.checked_mul(b.checked_sub(a)?)?)))
                    .collect::<Option<Vec<_>>>()?
            }
            Kind::Stitching {
                functions,
                bounds,
                encode,
            } => {
                let first = bounds.partition_point(|&b| b <= x.lo);
                let last = bounds.partition_point(|&b| b <= x.hi);
                (first..=last)
                    .map(|k| {
                        let lo = if k == 0 { d0 } else { bounds[k - 1] };
                        let hi = bounds.get(k).copied().unwrap_or(d1);
                        let [e0, e1] = encode[k];
                        let encoded = x.within(lo, hi)?.map(|x| interpolate(x, lo, hi, e0, e1))?;
                        functions[k].bounds(encoded)
                    })
                    .reduce(|a, b| Some(hulls(a?, b?)))??
            }
            Kind::Calculator(_) => return None,
        };
        Some(match &self.range {
            Some(range) => y
                .into_iter()
                .zip(range)
                .map(|(v, &[lo, hi])| v.clamp(lo, hi))
                .collect(),
            None => y,
        })
    }
}

fn hulls(a: Vec<Bounds>, b: Vec<Bounds>) -> Vec<Bounds> {
    a.into_iter().zip(b).map(|(a, b)| a.hull(b)).collect()
}

impl Sampled {
    /// The bounds of the outputs of a table of one input: the ends when no
    /// sample is between them, else every value that `Decode` gives.
    fn bounds(&self, x: Bounds, [d0, d1]: [Fixed; 2], outputs: usize) -> Option<Vec<Bounds>> {
        let [e0, e1] = self.encode[0];
        let encoded = x.map(|x| interpolate(x, d0, d1, e0, e1))?;
        let lo = position(encoded.lo, self.size[0]).ok()?;
        let hi = position(encoded.hi, self.size[0]).ok()?;
        let full = ((1i128 << self.bits) - 1) << 32;
        (0..outputs)
            .map(|j| {
                let ends = if lo.0 == hi.0 {
                    [lo, hi].map(|p| self.interpolate(&[p], &[outputs], 0, j))
                } else {
                    [0, full]
                };
                let [a, b] = ends.map(|s| self.decoded(s, j).ok());
                // The product of the greatest value fits, so every value
                // takes the same path of `decoded`.
                self.product(ends[0].max(ends[1]), j)?;
                Some(Bounds::new(a?, b?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
