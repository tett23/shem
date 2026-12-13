//! Relative-colorimetric CMYK proof transforms (docs/adr/0086).

use super::{
    Curve, D50, MAX_GRID_POINTS, MAX_PROFILE_BYTES, Pcs, Tags, clamp_unit, curves_at, pcs_xyz,
    s15_at, span, u16_at, u32_at,
};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round, round_shift};
use std::collections::BTreeSet;

const UNIT: i128 = 1 << 32;

pub(super) fn simplex<const OUT: usize>(
    grid: &[usize],
    samples: &[u16],
    input: &[Fixed],
) -> Result<[Fixed; OUT]> {
    let mut fractions = [(0, 0, 0); 4];
    let mut stride = OUT;
    let mut base = 0;
    for (axis, &points) in grid.iter().enumerate().rev() {
        if points == 1 {
            fractions[axis] = (0, axis, 0);
            continue;
        }
        let pos = i128::from(clamp_unit(input[axis]).raw()) * (points - 1) as i128;
        let lower = (pos >> 32).min((points - 2) as i128);
        base += lower as usize * stride;
        fractions[axis] = (pos - lower * UNIT, axis, stride);
        stride *= points;
    }
    let axes = &mut fractions[..grid.len()];
    axes.sort_unstable_by_key(|&(fraction, axis, _)| (std::cmp::Reverse(fraction), axis));

    let mut sum = [0; OUT];
    let mut previous = UNIT;
    for (fraction, _, stride) in axes.iter().copied().chain([(0, 0, 0)]) {
        for (channel, value) in sum.iter_mut().enumerate() {
            *value += (previous - fraction) * i128::from(samples[base + channel]);
        }
        previous = fraction;
        base += stride;
    }
    let mut output = [Fixed::ZERO; OUT];
    for (channel, value) in output.iter_mut().enumerate() {
        *value = Fixed::from_wide(div_round(sum[channel], 65535))?;
    }
    Ok(output)
}

struct ProofClut {
    grid: Vec<usize>,
    samples: Vec<u16>,
}

impl ProofClut {
    fn read(t: &[u8], at: usize, grid: Vec<usize>, size: usize, outputs: usize) -> Option<Self> {
        let points = grid.iter().try_fold(1usize, |total, &points| {
            if points < 2 {
                return None;
            }
            total.checked_mul(points).filter(|&n| n <= MAX_GRID_POINTS)
        })?;
        let samples = values(span(t, at, points.checked_mul(outputs)?, size)?, size);
        Some(Self { grid, samples })
    }
}

fn values(data: &[u8], size: usize) -> Vec<u16> {
    data.chunks_exact(size)
        .map(|b| match b {
            [v] => u16::from(*v) * 257,
            [hi, lo] => u16::from_be_bytes([*hi, *lo]),
            _ => unreachable!("an ICC table has 8-bit or 16-bit values"),
        })
        .collect()
}

fn matrix_at(t: &[u8], at: usize, terms: usize) -> Option<[Fixed; 12]> {
    let mut matrix = [Fixed::ZERO; 12];
    for (i, value) in matrix.iter_mut().take(terms).enumerate() {
        *value = s15_at(t, at + 4 * i)?;
    }
    Some(matrix)
}

fn matrix_eval(matrix: &[Fixed; 12], input: &mut [Fixed]) -> Result<()> {
    let values = [input[0], input[1], input[2]];
    for (r, out) in input.iter_mut().enumerate() {
        let offset = i128::from(matrix[9 + r].raw()) * UNIT;
        let sum = matrix[3 * r..3 * r + 3]
            .iter()
            .zip(values)
            .map(|(coefficient, value)| i128::from(coefficient.raw()) * i128::from(value.raw()))
            .sum::<i128>()
            + offset;
        *out = clamp_unit(Fixed::from_wide(round_shift(sum, 32))?);
    }
    Ok(())
}

fn evaluate_curves(curves: &[Curve], input: &mut [Fixed]) -> Result<()> {
    for (curve, value) in curves.iter().zip(input) {
        *value = curve.eval_for_proof(*value)?;
    }
    Ok(())
}

struct ProofLut {
    before: Vec<Curve>,
    middle: Vec<Curve>,
    after: Vec<Curve>,
    matrix: Option<[Fixed; 12]>,
    clut: ProofClut,
    pcs: Pcs,
    order: Order,
}

enum Order {
    Legacy,
    AToB,
    BToA,
}

impl ProofLut {
    fn read(t: &[u8], forward: bool, lab: bool, version: u8) -> Option<Self> {
        let (inputs, outputs) = if forward { (4, 3) } else { (3, 4) };
        if (usize::from(*t.get(8)?), usize::from(*t.get(9)?)) != (inputs, outputs) {
            return None;
        }
        let signature = t.get(..4)?;
        match signature {
            b"mft1" | b"mft2" => {
                let wide = signature == b"mft2";
                let (n_in, n_out, size, at) = if wide {
                    (
                        usize::from(u16_at(t, 48)?),
                        usize::from(u16_at(t, 50)?),
                        2,
                        52,
                    )
                } else {
                    (256, 256, 1, 48)
                };
                if n_in < 2 || n_out < 2 {
                    return None;
                }
                let grid = vec![usize::from(*t.get(10)?); inputs];
                let tables = |at, channels, entries| {
                    let data = span(t, at, channels * entries, size)?;
                    Some(
                        data.chunks_exact(entries * size)
                            .map(|bytes| Curve::table(values(bytes, size)))
                            .collect(),
                    )
                };
                let before = tables(at, inputs, n_in)?;
                let clut_at = at + inputs * n_in * size;
                let clut = ProofClut::read(t, clut_at, grid, size, outputs)?;
                let after = tables(clut_at + clut.samples.len() * size, outputs, n_out)?;
                let pcs = match (lab, wide) {
                    (true, true) => Pcs::LegacyLab,
                    (true, false) => Pcs::Lab,
                    // ICC does not define an 8-bit XYZ encoding.
                    (false, false) => return None,
                    (false, true) => Pcs::Xyz,
                };
                let matrix = (!forward && !lab).then(|| matrix_at(t, 12, 9)).flatten();
                Some(Self {
                    before,
                    middle: Vec::new(),
                    after,
                    matrix,
                    clut,
                    pcs,
                    order: Order::Legacy,
                })
            }
            b"mAB " if version == 4 && forward => Self::read_v4(t, true, inputs, outputs, lab),
            b"mBA " if version == 4 && !forward => Self::read_v4(t, false, inputs, outputs, lab),
            _ => None,
        }
    }

    fn read_v4(t: &[u8], forward: bool, inputs: usize, outputs: usize, lab: bool) -> Option<Self> {
        let offset = |at| {
            let value = u32_at(t, at)? as usize;
            (value == 0 || (32..t.len()).contains(&value) && value.is_multiple_of(4))
                .then_some(value)
        };
        let (b, matrix, m, clut, a) = (
            offset(12)?,
            offset(16)?,
            offset(20)?,
            offset(24)?,
            offset(28)?,
        );
        if [b, clut, a].contains(&0) || (matrix == 0) != (m == 0) {
            return None;
        }
        let a = curves_at(t, a, 4)?;
        let b = curves_at(t, b, 3)?;
        let middle = if m == 0 {
            Vec::new()
        } else {
            curves_at(t, m, 3)?
        };
        let matrix = if matrix == 0 {
            None
        } else {
            Some(matrix_at(t, matrix, 12)?)
        };
        let grid = span(t, clut, inputs, 1)?
            .iter()
            .map(|&g| usize::from(g))
            .collect();
        let size = usize::from(*t.get(clut + 16)?);
        if !matches!(size, 1 | 2) {
            return None;
        }
        let clut = ProofClut::read(t, clut + 20, grid, size, outputs)?;
        let (before, after, order) = if forward {
            (a, b, Order::AToB)
        } else {
            (b, a, Order::BToA)
        };
        Some(Self {
            before,
            middle,
            after,
            matrix,
            clut,
            pcs: if lab { Pcs::Lab } else { Pcs::Xyz },
            order,
        })
    }

    fn eval<const IN: usize, const OUT: usize>(&self, mut v: [Fixed; IN]) -> Result<[Fixed; OUT]> {
        if let Order::Legacy = self.order
            && let Some(matrix) = &self.matrix
        {
            matrix_eval(matrix, &mut v)?;
        }
        evaluate_curves(&self.before, &mut v)?;
        if let Order::BToA = self.order {
            if let Some(matrix) = &self.matrix {
                matrix_eval(matrix, &mut v)?;
            }
            evaluate_curves(&self.middle, &mut v)?;
        }
        let mut o = simplex::<OUT>(&self.clut.grid, &self.clut.samples, &v)?;
        if let Order::AToB = self.order {
            evaluate_curves(&self.middle, &mut o)?;
            if let Some(matrix) = &self.matrix {
                matrix_eval(matrix, &mut o)?;
            }
        }
        evaluate_curves(&self.after, &mut o)?;
        Ok(o)
    }
}

pub(super) fn strict_tags(d: &[u8]) -> Option<Tags<'_>> {
    let count = u32_at(d, 128)? as usize;
    let table = span(d, 132, count, 12)?;
    let table_end = 132 + table.len();
    let mut tags = Vec::with_capacity(count);
    let mut names = BTreeSet::new();
    let mut ranges = Vec::with_capacity(count);
    for entry in table.as_chunks::<12>().0 {
        let name = &entry[..4];
        let at = u32_at(entry, 4)? as usize;
        let len = u32_at(entry, 8)? as usize;
        if at < table_end || !at.is_multiple_of(4) || len < 8 || !names.insert(name) {
            return None;
        }
        let bytes = span(d, at, len, 1)?;
        tags.push((name, bytes));
        ranges.push((at, at + len));
    }
    ranges.sort_unstable();
    ranges.dedup();
    if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return None;
    }
    Some(Tags(tags))
}

/// The relative-colorimetric transforms of a CMYK output profile (docs/adr/0086).
pub struct ProofProfile {
    forward: ProofLut,
    reverse: ProofLut,
    /// The media white, if present.
    pub media_white: Option<[Fixed; 3]>,
    /// SHA-256 of the supplied profile bytes.
    pub sha256: [u8; 32],
}

impl ProofProfile {
    /// Decodes the profile with the A2B1 and B2A1 transforms required for proofing.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let invalid = || Error::new("cannot read the CMYK output ICC profile A2B1 and B2A1");
        Self::read(data).ok_or_else(invalid)
    }

    fn read(data: &[u8]) -> Option<Self> {
        let len = u32_at(data, 0)? as usize;
        let d = data.get(..len)?;
        if !(132..=MAX_PROFILE_BYTES).contains(&len)
            || len != data.len()
            || &d[12..20] != b"prtrCMYK"
            || &d[36..40] != b"acsp"
            || !matches!(d[8], 2 | 4)
        {
            return None;
        }
        let lab = match &d[20..24] {
            b"XYZ " => false,
            b"Lab " => true,
            _ => return None,
        };
        let tags = strict_tags(d)?;
        Some(Self {
            forward: ProofLut::read(tags.get(b"A2B1")?, true, lab, d[8])?,
            reverse: ProofLut::read(tags.get(b"B2A1")?, false, lab, d[8])?,
            media_white: tags.xyz(b"wtpt")?,
            sha256: crate::crypto::sha256(data),
        })
    }

    /// Converts CMYK coverages to media-relative XYZ.
    pub fn cmyk_to_xyz(&self, cmyk: [u16; 4]) -> Result<[Fixed; 3]> {
        self.cmyk_fixed_to_xyz(cmyk.map(crate::transparency::to_fixed))
    }

    fn cmyk_fixed_to_xyz(&self, input: [Fixed; 4]) -> Result<[Fixed; 3]> {
        if input == [Fixed::ZERO; 4] {
            return Ok(D50);
        }
        pcs_xyz(self.forward.pcs, self.forward.eval::<4, 3>(input)?)
    }

    /// Converts media-relative XYZ to CMYK coverages.
    pub fn xyz_to_cmyk(&self, xyz: [Fixed; 3]) -> Result<[u16; 4]> {
        let input = encode_xyz(self.reverse.pcs, xyz)?;
        Ok(self
            .reverse
            .eval::<3, 4>(input)?
            .map(crate::transparency::from_fixed))
    }
}

fn encode_xyz(pcs: Pcs, xyz: [Fixed; 3]) -> Result<[Fixed; 3]> {
    if let Pcs::Xyz = pcs {
        return Ok(xyz.map(|v| {
            clamp_unit(Fixed::from_raw(
                div_round(i128::from(v.raw()) * 32768, 65535) as i64,
            ))
        }));
    }
    let [x, y, z] = xyz;
    let f = |v: Fixed, white: Fixed| -> Result<Fixed> {
        let v = v.checked_div(white)?;
        if v > super::ratio(216, 24389) {
            rational_power(v, 1, 3)
        } else {
            v.checked_mul(super::ratio(841, 108))?
                .checked_add(super::ratio(4, 29))
        }
    };
    let (fx, fy, fz) = (f(x, D50[0])?, f(y, D50[1])?, f(z, D50[2])?);
    let l = fy
        .checked_mul(Fixed::from_int(116)?)?
        .checked_sub(Fixed::from_int(16)?)?;
    let ab = |hi: Fixed, lo: Fixed, scale| {
        hi.checked_sub(lo)?
            .checked_mul(Fixed::from_int(scale)?)?
            .checked_add(Fixed::from_int(128)?)
    };
    let a = ab(fx, fy, 500)?;
    let b = ab(fy, fz, 200)?;
    let (l_scale, ab_scale) = if let Pcs::LegacyLab = pcs {
        (super::ratio(65280, 100 * 65535), super::ratio(256, 65535))
    } else {
        (super::ratio(1, 100), super::ratio(1, 255))
    };
    Ok([
        l.checked_mul(l_scale)?,
        a.checked_mul(ab_scale)?,
        b.checked_mul(ab_scale)?,
    ]
    .map(clamp_unit))
}

#[cfg(test)]
pub(crate) mod tests;

mod calibration;
pub use calibration::{ProofDirection, ProofSample, ProofTable, Simulation};

mod rational;

pub(super) fn curve_power(base: Fixed, exponent: Fixed) -> Result<Fixed> {
    rational::pow(base, exponent.raw(), 1 << 32)
}

pub(in crate::color) use rational::pow as rational_power;
