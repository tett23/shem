//! Bounds of the colors of a profile over ranges of its components.
//!
//! Each step of the pipeline gives bounds of its outputs from those of its
//! inputs. Where a step is neither monotone nor bounded here, there are
//! none, and the caller computes each color.

use super::{Clut, Curve, D50, Icc, Lut, Pcs, Pipeline, Shape, Space, encode8, unit16};
use crate::color::cie::{Matrix3, ratio};
use crate::color::{Rendering, RgbBounds};
use crate::content::RenderingIntent;
use crate::fixed::bounds::Bounds;
use crate::fixed::{Fixed, div_round, round_shift};

fn clamp_unit(v: Bounds) -> Bounds {
    v.clamp(Fixed::ZERO, Fixed::ONE)
}

/// The bounds of `power` in `super`: a base below 0 counts as 0, but to the
/// power 0.
fn power(base: Bounds, g: Fixed) -> Option<Bounds> {
    base.clamp(Fixed::ZERO, base.hi.max(Fixed::ZERO)).pow(g)
}

/// The bounds of `below(x)` under `at` and of `above(x)` from it.
fn split(
    x: Bounds,
    at: Fixed,
    below: impl Fn(Bounds) -> Option<Bounds>,
    above: impl Fn(Bounds) -> Option<Bounds>,
) -> Option<Bounds> {
    if x.hi < at {
        below(x)
    } else if x.lo >= at {
        above(x)
    } else {
        Some(below(Bounds { lo: x.lo, hi: at })?.hull(above(Bounds { lo: at, hi: x.hi })?))
    }
}

impl Shape {
    fn bounds(&self, x: Bounds) -> Option<Bounds> {
        let x = clamp_unit(x);
        let scaled = |x: Bounds, by: Fixed| x.map(|x| by.checked_mul(x));
        let shifted = |x: Bounds, by: Fixed| x.map(|x| x.checked_add(by));
        let y = match self {
            Shape::Identity => x,
            Shape::Power(g) => power(x, *g)?,
            Shape::Table(entries) => {
                // Linear between the entries.
                let last = entries.len() - 1;
                let cell = |x: Fixed| ((i128::from(x.raw()) * last as i128) >> 32) as usize;
                let inner = &entries[(cell(x.lo) + 1).min(last)..(cell(x.hi) + 1).min(last)];
                let ends = x.map(|x| self.eval(x))?;
                inner
                    .iter()
                    .map(|&v| Bounds::point(Fixed::from_raw(unit16(v) as i64)))
                    .fold(ends, Bounds::hull)
            }
            Shape::Parametric(kind, [g, a, b, c, d, e, f]) => {
                let raised =
                    |x: Bounds, by: Fixed| shifted(power(shifted(scaled(x, *a)?, *b)?, *g)?, by);
                let t = shifted(scaled(x, *a)?, *b)?;
                let zero = Fixed::ZERO;
                match kind {
                    0 => power(x, *g)?,
                    1 | 2 => {
                        let c = if *kind == 1 { zero } else { *c };
                        split(
                            t,
                            zero,
                            |_| Some(Bounds::point(c)),
                            |t| shifted(power(t, *g)?, c),
                        )?
                    }
                    3 => split(x, *d, |x| scaled(x, *c), |x| raised(x, zero))?,
                    _ => split(x, *d, |x| shifted(scaled(x, *c)?, *f), |x| raised(x, *e))?,
                }
            }
        };
        Some(clamp_unit(y))
    }
}

impl Curve {
    /// The table of the 8-bit samples holds the values of the shape.
    fn bounds(&self, x: Bounds) -> Option<Bounds> {
        self.shape.bounds(x)
    }
}

/// A range of an input within a cell of a CLUT: the cell, and the fractions
/// of its ends.
type Side = (usize, [i128; 2]);

impl Clut {
    /// The bounds of the outputs: any output when an input crosses a grid
    /// point.
    fn bounds(&self, x: &[Bounds]) -> Option<[Bounds; 3]> {
        let side = |(x, &g): (&Bounds, &usize)| -> Option<Side> {
            if g < 2 {
                return Some((0, [0, 0]));
            }
            let [lo, hi] = [x.lo, x.hi]
                .map(|v| i128::from(v.clamp(Fixed::ZERO, Fixed::ONE).raw()) * (g as i128 - 1));
            let cell = ((lo >> 32) as usize).min(g - 2);
            let fractions = [lo, hi].map(|v| v - ((cell as i128) << 32));
            (fractions[1] <= 1 << 32).then_some((cell, fractions))
        };
        let Some(sides) = x
            .iter()
            .zip(&self.grid)
            .map(side)
            .collect::<Option<Vec<_>>>()
        else {
            return Some([Bounds::UNIT; 3]);
        };
        let ends = self.corner_bounds(&sides, 0);
        let bounds = |k: usize| {
            Some(Bounds {
                lo: Fixed::from_wide(ends[0][k]).ok()?,
                hi: Fixed::from_wide(ends[1][k]).ok()?,
            })
        };
        Some([bounds(0)?, bounds(1)?, bounds(2)?])
    }

    /// The least and the greatest outputs of [`Clut::corner`]. The value
    /// `low + round((high − low) × f)` is monotone in `f` and rises with
    /// `high`. It rises with `low` too but for one unit: when `low` rises by
    /// `n`, the rounded product falls by `n × f + 1 ≤ n + 1` at most.
    fn corner_bounds(&self, sides: &[Side], offset: usize) -> [[i128; 3]; 2] {
        let depth = self.grid.len() - sides.len();
        let Some((&(cell, fractions), rest)) = sides.split_first() else {
            return [[0, 1, 2].map(|k| unit16(self.data[offset + k])); 2];
        };
        let stride = 3 * self.grid[depth + 1..].iter().product::<usize>();
        let low = self.corner_bounds(rest, offset + cell * stride);
        if fractions == [0, 0] {
            return low;
        }
        let high = self.corner_bounds(rest, offset + (cell + 1) * stride);
        let at = |end: usize, k: usize| {
            fractions.map(|f| low[end][k] + round_shift((high[end][k] - low[end][k]) * f, 32))
        };
        [
            [0, 1, 2].map(|k| at(0, k)[0].min(at(0, k)[1]) - 1),
            [0, 1, 2].map(|k| at(1, k)[0].max(at(1, k)[1]) + 1),
        ]
    }
}

/// The bounds of the sum of the products of a row, rounded once.
fn dot(row: &[Fixed], v: &[Bounds]) -> Option<Bounds> {
    let (lo, hi) = extremes(row.iter().map(|c| i128::from(c.raw())).zip(v));
    let narrow = |v: i128| Fixed::from_wide(round_shift(v, 32)).ok();
    Some(Bounds {
        lo: narrow(lo)?,
        hi: narrow(hi)?,
    })
}

/// The least and the greatest sum of the products of coefficients and
/// values.
fn extremes<'a>(products: impl Iterator<Item = (i128, &'a Bounds)>) -> (i128, i128) {
    products.fold((0, 0), |(lo, hi), (c, v)| {
        let (a, b) = (c * i128::from(v.lo.raw()), c * i128::from(v.hi.raw()));
        (lo + a.min(b), hi + a.max(b))
    })
}

fn apply(m: &Matrix3, v: &[Bounds; 3]) -> Option<[Bounds; 3]> {
    Some([dot(&m[0..3], v)?, dot(&m[3..6], v)?, dot(&m[6..9], v)?])
}

impl Lut {
    fn bounds(&self, x: &[Bounds]) -> Option<[Bounds; 3]> {
        let curves = |curves: &[Curve], v: [Bounds; 3]| -> Option<[Bounds; 3]> {
            Some([
                curves[0].bounds(v[0])?,
                curves[1].bounds(v[1])?,
                curves[2].bounds(v[2])?,
            ])
        };
        let v = x
            .iter()
            .enumerate()
            .map(|(i, &x)| self.a.get(i).map_or(Some(x), |curve| curve.bounds(x)))
            .collect::<Option<Vec<_>>>()?;
        let mut o = match &self.clut {
            Some(clut) => clut.bounds(&v)?,
            None => v.try_into().ok()?,
        };
        if !self.m.is_empty() {
            o = curves(&self.m, o)?;
        }
        if let Some(e) = &self.matrix {
            let input = o.map(clamp_unit);
            let row = |r: usize| -> Option<Bounds> {
                dot(&e[3 * r..3 * r + 3], &input)?
                    .plus(Bounds::point(e[9 + r]))
                    .map(clamp_unit)
            };
            o = [row(0)?, row(1)?, row(2)?];
        }
        pcs_xyz(self.pcs, curves(&self.b, o)?)
    }
}

/// The bounds of `pcs_xyz` in `super`.
fn pcs_xyz(pcs: Pcs, o: [Bounds; 3]) -> Option<[Bounds; 3]> {
    let scale = |v: Bounds, num: i64, den: i64| {
        v.map(|v| {
            Fixed::from_wide(div_round(
                i128::from(v.raw()) * i128::from(num),
                i128::from(den),
            ))
        })
    };
    let half = Bounds::point(Fixed::from_raw(128 << 32));
    let ab = |v: Bounds, num: i64, den: i64| scale(v, num, den)?.minus(half);
    match pcs {
        Pcs::Xyz => Some([
            scale(o[0], 65535, 32768)?,
            scale(o[1], 65535, 32768)?,
            scale(o[2], 65535, 32768)?,
        ]),
        Pcs::Lab => lab_xyz([scale(o[0], 100, 1)?, ab(o[1], 255, 1)?, ab(o[2], 255, 1)?]),
        Pcs::LegacyLab => lab_xyz([
            scale(o[0], 65535 * 100, 65280)?,
            ab(o[1], 65535, 256)?,
            ab(o[2], 65535, 256)?,
        ]),
    }
}

/// The bounds of `lab_xyz` of [`super::super::cie`] under D50.
fn lab_xyz([l, a, b]: [Bounds; 3]) -> Option<[Bounds; 3]> {
    let over = |v: Bounds, by: i64| v.map(|v| v.checked_div(Fixed::from_int(by)?));
    let m = over(l.plus(Bounds::point(Fixed::from_raw(16 << 32)))?, 116)?;
    let fl = m.plus(over(a, 500)?)?;
    let fn_ = m.minus(over(b, 200)?)?;
    let cube = |x: Bounds| x.map(|x| x.checked_mul(x)?.checked_mul(x));
    let line = |x: Bounds| x.map(|x| ratio(108, 841).checked_mul(x.checked_sub(ratio(4, 29))?));
    let g = |x: Bounds| split(x, ratio(6, 29), line, cube);
    let under = |white: Fixed, x: Bounds| x.map(|x| white.checked_mul(x));
    Some([under(D50[0], g(fl)?)?, g(m)?, under(D50[2], g(fn_)?)?])
}

/// The bounds of the linear sRGB of `xyz = matrix × v`, where `v` has a
/// column of `columns`, by the product of the two matrices: the bounds of
/// each XYZ alone would lose how the three vary together.
///
/// Each XYZ is rounded, off by half a unit, so that the result is off by
/// half the sum of the magnitudes of its row, and half a unit of its own.
fn linear(
    to_srgb: &Matrix3,
    matrix: &[Fixed],
    columns: usize,
    v: &[Bounds],
) -> Option<[Bounds; 3]> {
    let row = |r: usize| -> Option<Bounds> {
        let row = [0, 1, 2].map(|k| i128::from(to_srgb[3 * r + k].raw()));
        let product = (0..columns).map(|j| {
            (0..3)
                .map(|k| row[k] * i128::from(matrix[columns * k + j].raw()))
                .sum::<i128>()
        });
        let (lo, hi) = extremes(product.zip(v));
        let error = (row.iter().map(|c| c.abs()).sum::<i128>() >> 33) + 2;
        Some(Bounds {
            lo: Fixed::from_wide((lo >> 64) - error).ok()?,
            hi: Fixed::from_wide((hi >> 64) + 1 + error).ok()?,
        })
    };
    Some([row(0)?, row(1)?, row(2)?])
}

impl Icc {
    /// The bounds of [`Icc::rgb`] over ranges of the components; none for a
    /// profile of Lab, and where a step has none.
    pub(in crate::color) fn rgb_bounds(
        &self,
        values: &[Bounds],
        rendering: Rendering,
    ) -> Option<RgbBounds> {
        if self.space == Space::Lab {
            return None;
        }
        let path = self.path(rendering.intent);
        let x: Vec<Bounds> = values.iter().map(|&v| clamp_unit(v)).collect();
        let absolute = rendering.intent == RenderingIntent::AbsoluteColorimetric;
        let compensated = !absolute && rendering.black_point && path.black > Fixed::ZERO;
        let plain = !absolute && !compensated;
        let (matrix, curved): (&[Fixed], Vec<Bounds>) = match &path.pipeline {
            Pipeline::Lut(lut) => (&[], lut.bounds(&x)?.to_vec()),
            Pipeline::Matrix { curves, matrix } => (
                matrix,
                curves
                    .iter()
                    .zip(&x)
                    .map(|(curve, &x)| curve.bounds(x))
                    .collect::<Option<_>>()?,
            ),
            Pipeline::Gray { curve, lab: false } => (&D50, vec![curve.bounds(x[0])?]),
            Pipeline::Gray { curve, lab: true } => {
                let hundred = |v: Fixed| v.checked_mul(Fixed::from_int(100)?);
                let zero = Bounds::point(Fixed::ZERO);
                let l = curve.bounds(x[0])?.map(hundred)?;
                (&[], lab_xyz([l, zero, zero])?.to_vec())
            }
        };
        let columns = matrix.len() / 3;
        let linear = if plain && columns > 0 {
            linear(&self.to_srgb, matrix, columns, &curved)?
        } else {
            let xyz: [Bounds; 3] = if columns > 0 {
                let row = |r: usize| dot(&matrix[columns * r..columns * (r + 1)], &curved);
                [row(0)?, row(1)?, row(2)?]
            } else {
                curved.try_into().ok()?
            };
            let adapted = |i: usize| -> Option<Bounds> {
                if absolute {
                    xyz[i].map(|v| v.checked_mul(self.absolute[i]))
                } else if compensated {
                    let scale = Fixed::ONE.checked_sub(path.black).ok()?;
                    let black = D50[i].checked_mul(path.black).ok()?;
                    xyz[i].map(|v| v.checked_sub(black)?.checked_div(scale))
                } else {
                    Some(xyz[i])
                }
            };
            apply(&self.to_srgb, &[adapted(0)?, adapted(1)?, adapted(2)?])?
        };
        Some(RgbBounds {
            lo: linear.map(|v| encode8(v.lo)),
            hi: linear.map(|v| encode8(v.hi)),
        })
    }
}

#[cfg(test)]
#[test]
fn adr0143_i2_a_clut_range_across_cells_has_unit_bounds() {
    let clut = Clut {
        grid: vec![3],
        data: vec![0, 100, 200, 300, 400, 500, 600, 700, 800],
    };
    let half = 1 << 31;
    let range = Bounds::new(Fixed::from_raw(half - 1), Fixed::from_raw(half + 1));
    assert_eq!(clut.bounds(&[range]), Some([Bounds::UNIT; 3]));
}
