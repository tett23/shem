//! ICC profiles of version 2 and 4 (ICC.1:2001-04, ICC.1:2022) and their
//! conversion to sRGB, in fixed-point numbers (docs/adr/0066).
//!
//! A profile is read once into the pipelines from its color space to the
//! PCS: the `A2B0`, `A2B1` and `A2B2` tags of `lut8Type`, `lut16Type` and
//! `lutAtoBType`, the matrix and TRC of RGB, and the gray TRC. A color goes
//! through the pipeline of its rendering intent to the XYZ of the PCS
//! (D50), takes the media white for the absolute intent or the black point
//! compensation, and goes to D65 by the Bradford adaptation and to sRGB by
//! the matrix and the transfer of IEC 61966-2-1.

use super::Rendering;
use super::cie::{Matrix3, apply, lab_xyz, ratio, to_srgb};
use crate::content::RenderingIntent;
use crate::error::Result;
use crate::fixed::{Fixed, div_round, div_round_i64, math, round_shift};
use std::sync::OnceLock;

/// The largest profile, in bytes (docs/adr/0066).
pub const MAX_PROFILE_BYTES: usize = 1 << 24;

/// The most points of a CLUT (docs/adr/0066).
const MAX_GRID_POINTS: usize = 1 << 24;

/// The D50 illuminant of the PCS as ICC.1 encodes it (s15Fixed16).
pub(crate) const D50: [Fixed; 3] = [
    Fixed::from_raw(0xf6d6 << 16),
    Fixed::ONE,
    Fixed::from_raw(0xd32d << 16),
];

/// The Y of `L* = 50`: a darker black point is compensated.
const MID_GRAY_Y: Fixed = ratio(184_186, 1_000_000);

/// The color space of the data of a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Gray,
    Rgb,
    Cmyk,
    Lab,
}

impl Space {
    fn components(self) -> usize {
        match self {
            Space::Gray => 1,
            Space::Rgb | Space::Lab => 3,
            Space::Cmyk => 4,
        }
    }

    /// The darkest color, whose PCS is the black point.
    fn darkest(self) -> [Fixed; 4] {
        match self {
            Space::Cmyk => [Fixed::ONE; 4],
            _ => [Fixed::ZERO; 4],
        }
    }
}

// ---------------------------------------------------------------------------
// Reading bytes.

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        d.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        d.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// An `s15Fixed16Number`.
fn s15_at(d: &[u8], at: usize) -> Option<Fixed> {
    let v = i32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?);
    Some(Fixed::from_raw(i64::from(v) << 16))
}

/// The bytes of `count × size` from `at`.
fn span(d: &[u8], at: usize, count: usize, size: usize) -> Option<&[u8]> {
    let end = count.checked_mul(size)?.checked_add(at)?;
    d.get(at..end)
}

/// The value `k / 255`, as a sample of 8 bits becomes a component
/// (docs/adr/0027).
fn byte_unit(k: usize) -> Fixed {
    Fixed::from_raw(div_round((k as i128) << 32, 255) as i64)
}

/// A 16-bit value of `[0, 65535]` as `[0, 1]`.
fn unit16(v: u16) -> i128 {
    i128::from(div_round_i64(i64::from(v) << 32, 65535))
}

fn clamp_unit(x: Fixed) -> Fixed {
    x.clamp(Fixed::ZERO, Fixed::ONE)
}

/// `base^g` of a base below 0 as 0.
fn power(base: Fixed, g: Fixed) -> Result<Fixed> {
    if base <= Fixed::ZERO {
        return Ok(if g == Fixed::ZERO {
            Fixed::ONE
        } else {
            Fixed::ZERO
        });
    }
    math::pow(base, g)
}

// ---------------------------------------------------------------------------
// Curves.

#[derive(Debug, PartialEq, Eq)]
enum Shape {
    Identity,
    Power(Fixed),
    /// A table of at least two entries over `[0, 1]`.
    Table(Vec<u16>),
    /// A `parametricCurveType` of its function type and parameters
    /// `g a b c d e f`.
    Parametric(u16, [Fixed; 7]),
}

impl Shape {
    fn eval(&self, x: Fixed) -> Result<Fixed> {
        self.eval_with(x, power)
    }

    fn eval_with(&self, x: Fixed, power: fn(Fixed, Fixed) -> Result<Fixed>) -> Result<Fixed> {
        let x = clamp_unit(x);
        let y = match self {
            Shape::Identity => x,
            Shape::Power(g) => power(x, *g)?,
            Shape::Table(t) => {
                let last = t.len() - 1;
                let pos = i128::from(x.raw()) * last as i128;
                let i = ((pos >> 32) as usize).min(last - 1);
                let f = (pos - ((i as i128) << 32)) as i64;
                // Within 2^48, for a fraction up to 1.
                let v = i64::from(t[i]) * ((1i64 << 32) - f) + i64::from(t[i + 1]) * f;
                Fixed::from_raw(div_round_i64(v, 65535))
            }
            Shape::Parametric(kind, [g, a, b, c, d, e, f]) => {
                let t = a.checked_mul(x)?.checked_add(*b)?;
                match kind {
                    0 => power(x, *g)?,
                    1 if t >= Fixed::ZERO => power(t, *g)?,
                    1 => Fixed::ZERO,
                    2 if t >= Fixed::ZERO => power(t, *g)?.checked_add(*c)?,
                    2 => *c,
                    3 if x >= *d => power(t, *g)?,
                    3 => c.checked_mul(x)?,
                    _ if x >= *d => power(t, *g)?.checked_add(*e)?,
                    _ => c.checked_mul(x)?.checked_add(*f)?,
                }
            }
        };
        Ok(clamp_unit(y))
    }
}

/// A curve, with its values at the 8-bit samples when it computes powers.
#[derive(Debug, PartialEq, Eq)]
struct Curve {
    shape: Shape,
    at_bytes: Option<Box<[Fixed]>>,
}

impl Curve {
    fn new(shape: Shape) -> Option<Curve> {
        let at_bytes = match &shape {
            Shape::Power(_) | Shape::Parametric(..) => Some(
                (0..256)
                    .map(|k| shape.eval(byte_unit(k)).ok())
                    .collect::<Option<Box<[Fixed]>>>()?,
            ),
            _ => None,
        };
        Some(Curve { shape, at_bytes })
    }

    fn table(entries: Vec<u16>) -> Curve {
        Curve {
            shape: Shape::Table(entries),
            at_bytes: None,
        }
    }

    /// The value of the curve; that of an 8-bit sample comes from the
    /// table of the same values.
    fn eval(&self, x: Fixed) -> Result<Fixed> {
        if let Some(table) = &self.at_bytes {
            let k = round_shift(i128::from(clamp_unit(x).raw()) * 255, 32) as usize;
            if byte_unit(k) == x {
                return Ok(table[k]);
            }
        }
        self.shape.eval(x)
    }

    fn eval_for_proof(&self, x: Fixed) -> Result<Fixed> {
        self.shape.eval_with(x, proof::curve_power)
    }
}

/// A `curveType` or a `parametricCurveType` at `at`, with its length padded
/// to four bytes.
fn curve_at(d: &[u8], at: usize) -> Option<(Curve, usize)> {
    let (shape, len) = match d.get(at..at.checked_add(4)?)? {
        b"curv" => {
            let count = u32_at(d, at + 8)? as usize;
            let entries: Vec<u16> = span(d, at + 12, count, 2)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&b| u16::from_be_bytes(b))
                .collect();
            let shape = match entries.as_slice() {
                [] => Shape::Identity,
                // A u8Fixed8Number.
                [gamma] => Shape::Power(Fixed::from_raw(i64::from(*gamma) << 24)),
                _ => Shape::Table(entries),
            };
            (shape, 12 + 2 * count)
        }
        b"para" => {
            let kind = u16_at(d, at + 8)?;
            let count = *[1usize, 3, 4, 5, 7].get(usize::from(kind))?;
            let mut params = [Fixed::ZERO; 7];
            for (i, p) in params.iter_mut().take(count).enumerate() {
                *p = s15_at(d, at + 12 + 4 * i)?;
            }
            (Shape::Parametric(kind, params), 12 + 4 * count)
        }
        _ => return None,
    };
    Some((Curve::new(shape)?, len.div_ceil(4) * 4))
}

/// `count` curves one after the other from `at`.
fn curves_at(d: &[u8], at: usize, count: usize) -> Option<Vec<Curve>> {
    let mut at = at;
    (0..count)
        .map(|_| {
            let (curve, len) = curve_at(d, at)?;
            at = at.checked_add(len)?;
            Some(curve)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Lookup tables.

/// A CLUT: a grid of points on each input, three outputs at each point.
#[derive(Debug, PartialEq, Eq)]
struct Clut {
    grid: Vec<usize>,
    data: Vec<u16>,
}

impl Clut {
    /// The CLUT of `grid` points of `bytes`-byte values at `at`.
    fn read(d: &[u8], at: usize, grid: Vec<usize>, bytes: usize) -> Option<Clut> {
        let points = grid.iter().try_fold(1usize, |n, &g| {
            (g > 0).then_some(())?;
            n.checked_mul(g).filter(|&n| n <= MAX_GRID_POINTS)
        })?;
        let data = span(d, at, points * 3, bytes)?
            .chunks_exact(bytes)
            .map(|b| match b {
                [v] => u16::from(*v) * 257,
                _ => u16::from_be_bytes([b[0], b[1]]),
            })
            .collect();
        Some(Clut { grid, data })
    }

    /// The outputs at `x` by multilinear interpolation, one input after
    /// the other.
    fn eval(&self, x: &[Fixed]) -> Result<[Fixed; 3]> {
        let n = self.grid.len();
        let mut cells = [(0usize, 0i128); 15];
        let mut strides = [0usize; 15];
        let mut stride = 3;
        for d in (0..n).rev() {
            strides[d] = stride;
            stride *= self.grid[d];
        }
        for (d, cell) in cells.iter_mut().take(n).enumerate() {
            let g = self.grid[d];
            if g > 1 {
                let pos = i128::from(clamp_unit(x[d]).raw()) * (g as i128 - 1);
                let i = ((pos >> 32) as usize).min(g - 2);
                *cell = (i, pos - ((i as i128) << 32));
            }
        }
        let v = self.corner(&cells[..n], &strides[..n], 0);
        Ok([
            Fixed::from_wide(v[0])?,
            Fixed::from_wide(v[1])?,
            Fixed::from_wide(v[2])?,
        ])
    }

    fn corner(&self, cells: &[(usize, i128)], strides: &[usize], offset: usize) -> [i128; 3] {
        let Some((&(i, f), rest)) = cells.split_first() else {
            return [0, 1, 2].map(|k| unit16(self.data[offset + k]));
        };
        let low = self.corner(rest, &strides[1..], offset + i * strides[0]);
        if f == 0 {
            return low;
        }
        let high = self.corner(rest, &strides[1..], offset + (i + 1) * strides[0]);
        [0, 1, 2].map(|k| low[k] + round_shift((high[k] - low[k]) * f, 32))
    }
}

/// The encoding of the PCS at the end of a lookup table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pcs {
    Xyz,
    /// The Lab of version 4 and of `lut8Type`.
    Lab,
    /// The 16-bit Lab of version 2, which `lut16Type` keeps.
    LegacyLab,
}

/// A `lut8Type`, `lut16Type` or `lutAtoBType`: curves, a CLUT, curves, a
/// matrix and curves, each but the last optional.
#[derive(Debug, PartialEq, Eq)]
struct Lut {
    a: Vec<Curve>,
    clut: Option<Clut>,
    m: Vec<Curve>,
    matrix: Option<[Fixed; 12]>,
    b: Vec<Curve>,
    pcs: Pcs,
    /// Whether a Lab input takes the 16-bit encoding of version 2.
    legacy: bool,
}

impl Lut {
    /// A `lut8Type` or a `lut16Type` of `inputs` channels.
    fn read_legacy(t: &[u8], inputs: usize, lab: bool) -> Option<Lut> {
        let wide = &t[..4] == b"mft2";
        let (n_in, n_out) = (usize::from(*t.get(8)?), usize::from(*t.get(9)?));
        let grid = usize::from(*t.get(10)?);
        if n_in != inputs || n_out != 3 {
            return None;
        }
        let (entries_in, entries_out, size, at) = if wide {
            (
                usize::from(u16_at(t, 48)?),
                usize::from(u16_at(t, 50)?),
                2,
                52,
            )
        } else {
            (256, 256, 1, 48)
        };
        if entries_in < 2 || entries_out < 2 {
            return None;
        }
        let tables = |at: usize, count: usize, entries: usize| -> Option<Vec<Curve>> {
            Some(
                span(t, at, count * entries, size)?
                    .chunks_exact(entries * size)
                    .map(|table| {
                        Curve::table(
                            table
                                .chunks_exact(size)
                                .map(|b| match b {
                                    [v] => u16::from(*v) * 257,
                                    _ => u16::from_be_bytes([b[0], b[1]]),
                                })
                                .collect(),
                        )
                    })
                    .collect(),
            )
        };
        let a = tables(at, n_in, entries_in)?;
        let clut_at = at + n_in * entries_in * size;
        let clut = Clut::read(t, clut_at, vec![grid; n_in], size)?;
        let b = tables(clut_at + clut.data.len() * size, 3, entries_out)?;
        let pcs = match (lab, wide) {
            (false, _) => Pcs::Xyz,
            (true, true) => Pcs::LegacyLab,
            (true, false) => Pcs::Lab,
        };
        Some(Lut {
            a,
            clut: Some(clut),
            m: Vec::new(),
            matrix: None,
            b,
            pcs,
            legacy: wide,
        })
    }

    /// A `lutAtoBType` of `inputs` channels.
    fn read_atob(t: &[u8], inputs: usize, lab: bool) -> Option<Lut> {
        let (n_in, n_out) = (usize::from(*t.get(8)?), usize::from(*t.get(9)?));
        if n_in != inputs || n_out != 3 {
            return None;
        }
        let offset = |at: usize| u32_at(t, at).map(|o| o as usize);
        let [b, matrix, m, clut, a] = [12, 16, 20, 24, 28].map(offset);
        let (b, matrix, m, clut, a) = (b?, matrix?, m?, clut?, a?);
        if b == 0 {
            return None;
        }
        let optional = |at: usize, count: usize| match at {
            0 => Some(Vec::new()),
            _ => curves_at(t, at, count),
        };
        let clut = match clut {
            0 => None,
            at => {
                let grid = span(t, at, n_in, 1)?
                    .iter()
                    .map(|&g| usize::from(g))
                    .collect();
                let size = usize::from(*t.get(at + 16)?);
                if !matches!(size, 1 | 2) {
                    return None;
                }
                Some(Clut::read(t, at + 20, grid, size)?)
            }
        };
        if clut.is_none() && n_in != 3 {
            return None;
        }
        let matrix = match matrix {
            0 => None,
            at => {
                let mut values = [Fixed::ZERO; 12];
                for (i, v) in values.iter_mut().enumerate() {
                    *v = s15_at(t, at + 4 * i)?;
                }
                Some(values)
            }
        };
        Some(Lut {
            a: optional(a, n_in)?,
            clut,
            m: optional(m, 3)?,
            matrix,
            b: curves_at(t, b, 3)?,
            pcs: if lab { Pcs::Lab } else { Pcs::Xyz },
            legacy: false,
        })
    }

    /// The input of a Lab color in the encoding of the table.
    fn encode_lab(&self, [l, a, b]: [Fixed; 3]) -> Result<[Fixed; 3]> {
        let ab = |v: Fixed| v.checked_add(Fixed::from_int(128)?);
        Ok(if self.legacy {
            [
                l.checked_mul(ratio(65280, 100 * 65535))?,
                ab(a)?.checked_mul(ratio(256, 65535))?,
                ab(b)?.checked_mul(ratio(256, 65535))?,
            ]
        } else {
            [
                l.checked_div(Fixed::from_int(100)?)?,
                ab(a)?.checked_div(Fixed::from_int(255)?)?,
                ab(b)?.checked_div(Fixed::from_int(255)?)?,
            ]
        })
    }

    /// The PCS XYZ of the inputs of `[0, 1]`.
    fn eval(&self, x: &[Fixed]) -> Result<[Fixed; 3]> {
        self.eval_with(x, Clut::eval, Curve::eval)
    }

    fn eval_with(
        &self,
        x: &[Fixed],
        interpolate: impl FnOnce(&Clut, &[Fixed]) -> Result<[Fixed; 3]>,
        curve_at: fn(&Curve, Fixed) -> Result<Fixed>,
    ) -> Result<[Fixed; 3]> {
        let mut v = [Fixed::ZERO; 4];
        for (i, out) in v.iter_mut().enumerate().take(x.len()) {
            *out = match self.a.get(i) {
                Some(curve) => curve_at(curve, x[i])?,
                None => x[i],
            };
        }
        let mut o = match &self.clut {
            Some(clut) => interpolate(clut, &v[..x.len()])?,
            None => [v[0], v[1], v[2]],
        };
        if !self.m.is_empty() {
            for (k, out) in o.iter_mut().enumerate() {
                *out = curve_at(&self.m[k], *out)?;
            }
        }
        if let Some(e) = &self.matrix {
            let input = o.map(clamp_unit);
            for (r, out) in o.iter_mut().enumerate() {
                let sum = (0..3)
                    .map(|k| i128::from(e[3 * r + k].raw()) * i128::from(input[k].raw()))
                    .sum::<i128>();
                *out = clamp_unit(Fixed::from_wide(round_shift(sum, 32))?.checked_add(e[9 + r])?);
            }
        }
        for (k, out) in o.iter_mut().enumerate() {
            *out = curve_at(&self.b[k], *out)?;
        }
        pcs_xyz(self.pcs, o)
    }
}

/// The XYZ of the outputs of a lookup table in the encoding of its PCS.
fn pcs_xyz(pcs: Pcs, o: [Fixed; 3]) -> Result<[Fixed; 3]> {
    let scale = |v: Fixed, num: i64, den: i64| {
        Fixed::from_wide(div_round(
            i128::from(v.raw()) * i128::from(num),
            i128::from(den),
        ))
    };
    let ab = |v: Fixed, num: i64, den: i64| scale(v, num, den)?.checked_sub(Fixed::from_int(128)?);
    match pcs {
        // 1 + 32767/32768 is 0xFFFF.
        Pcs::Xyz => Ok([
            scale(o[0], 65535, 32768)?,
            scale(o[1], 65535, 32768)?,
            scale(o[2], 65535, 32768)?,
        ]),
        Pcs::Lab => lab_xyz(
            [scale(o[0], 100, 1)?, ab(o[1], 255, 1)?, ab(o[2], 255, 1)?],
            D50,
        ),
        Pcs::LegacyLab => lab_xyz(
            [
                scale(o[0], 65535 * 100, 65280)?,
                ab(o[1], 65535, 256)?,
                ab(o[2], 65535, 256)?,
            ],
            D50,
        ),
    }
}

// ---------------------------------------------------------------------------
// Pipelines.

#[derive(Debug, PartialEq, Eq)]
enum Pipeline {
    Lut(Lut),
    /// The matrix of the colorants after the TRC of each channel.
    Matrix {
        curves: Vec<Curve>,
        matrix: Matrix3,
    },
    /// The gray TRC, to the Y of the white, or to `L*` of a Lab PCS.
    Gray {
        curve: Curve,
        lab: bool,
    },
}

impl Pipeline {
    /// The PCS XYZ of the components, which are of `[0, 1]`, but `L*a*b*`
    /// for a profile of Lab.
    fn eval(&self, x: &[Fixed], space: Space) -> Result<[Fixed; 3]> {
        self.eval_with(x, space, Curve::eval)
    }

    fn eval_with(
        &self,
        x: &[Fixed],
        space: Space,
        curve_at: fn(&Curve, Fixed) -> Result<Fixed>,
    ) -> Result<[Fixed; 3]> {
        match self {
            Pipeline::Lut(lut) if space == Space::Lab => {
                lut.eval(&lut.encode_lab([x[0], x[1], x[2]])?.map(clamp_unit))
            }
            Pipeline::Lut(lut) => lut.eval(x),
            Pipeline::Matrix { curves, matrix } => {
                let linear = [
                    curve_at(&curves[0], x[0])?,
                    curve_at(&curves[1], x[1])?,
                    curve_at(&curves[2], x[2])?,
                ];
                apply(matrix, linear)
            }
            Pipeline::Gray { curve, lab } => {
                let y = curve_at(curve, x[0])?;
                if *lab {
                    lab_xyz(
                        [
                            y.checked_mul(Fixed::from_int(100)?)?,
                            Fixed::ZERO,
                            Fixed::ZERO,
                        ],
                        D50,
                    )
                } else {
                    Ok([D50[0].checked_mul(y)?, y, D50[2].checked_mul(y)?])
                }
            }
        }
    }
}

/// A pipeline with the Y of its black point: the Y of the darkest color,
/// or 0 when it is lighter than `L* = 50`.
#[derive(Debug, PartialEq, Eq)]
struct Path {
    pipeline: Pipeline,
    black: Fixed,
}

impl Path {
    fn new(pipeline: Pipeline, space: Space) -> Option<Path> {
        let darkest = space.darkest();
        let y = pipeline.eval(&darkest[..space.components()], space).ok()?[1];
        let black = if y > MID_GRAY_Y {
            Fixed::ZERO
        } else {
            y.max(Fixed::ZERO)
        };
        Some(Path { pipeline, black })
    }
}

// ---------------------------------------------------------------------------
// Profiles.

/// A readable ICC profile and its conversion to sRGB.
#[derive(Debug, PartialEq, Eq)]
pub struct Icc {
    space: Space,
    /// The `A2B0`, `A2B1` and `A2B2` tags.
    tags: [Option<Path>; 3],
    /// The matrix and TRC, or the gray TRC.
    trc: Option<Path>,
    /// The media white over the D50 white, for the absolute intent.
    absolute: [Fixed; 3],
    to_srgb: Matrix3,
}

/// The tags of a profile: their signatures and their bytes.
struct Tags<'a>(Vec<(&'a [u8], &'a [u8])>);

impl<'a> Tags<'a> {
    fn read(d: &'a [u8]) -> Option<Tags<'a>> {
        let count = u32_at(d, 128)? as usize;
        let table = span(d, 132, count, 12)?;
        table
            .as_chunks::<12>()
            .0
            .iter()
            .map(|e| {
                let at = u32_at(e, 4)? as usize;
                let len = u32_at(e, 8)? as usize;
                Some((&e[..4], span(d, at, len, 1)?))
            })
            .collect::<Option<_>>()
            .map(Tags)
    }

    fn get(&self, signature: &[u8; 4]) -> Option<&'a [u8]> {
        self.0
            .iter()
            .find(|(s, _)| s == signature)
            .map(|&(_, data)| data)
    }

    /// The tag of an `XYZType`: none if absent, an error if malformed.
    fn xyz(&self, signature: &[u8; 4]) -> Option<Option<[Fixed; 3]>> {
        let Some(t) = self.get(signature) else {
            return Some(None);
        };
        if t.get(..4)? != b"XYZ " {
            return None;
        }
        Some(Some([s15_at(t, 8)?, s15_at(t, 12)?, s15_at(t, 16)?]))
    }
}

impl Icc {
    pub(super) fn parse_for_proof(d: &[u8], n: usize) -> Option<Self> {
        if d.len() > MAX_PROFILE_BYTES
            || u32_at(d, 0)? as usize != d.len()
            || !matches!(d.get(8)?, 2 | 4)
        {
            return None;
        }
        proof::strict_tags(d)?;
        Self::parse(d, n)
    }

    /// Reads a profile of `n` components; none if it cannot be read
    /// (docs/adr/0066).
    pub fn parse(d: &[u8], n: usize) -> Option<Icc> {
        if d.len() < 132 || d.len() > MAX_PROFILE_BYTES || d.get(36..40)? != b"acsp" {
            return None;
        }
        // Versions 2 and 4; not iccMAX.
        let version = d[8];
        if !(2..=4).contains(&version) {
            return None;
        }
        let space = match &d[16..20] {
            b"GRAY" => Space::Gray,
            b"RGB " => Space::Rgb,
            b"CMYK" => Space::Cmyk,
            b"Lab " => Space::Lab,
            _ => return None,
        };
        if space.components() != n {
            return None;
        }
        let lab = match &d[20..24] {
            b"XYZ " => false,
            b"Lab " => true,
            _ => return None,
        };
        let tags = Tags::read(d)?;
        let lut = |signature: &[u8; 4]| -> Option<Option<Path>> {
            let Some(t) = tags.get(signature) else {
                return Some(None);
            };
            let lut = match t.get(..4)? {
                b"mft1" | b"mft2" => Lut::read_legacy(t, n, lab)?,
                b"mAB " => Lut::read_atob(t, n, lab)?,
                _ => return None,
            };
            Path::new(Pipeline::Lut(lut), space).map(Some)
        };
        let tags_of_intents = [lut(b"A2B0")?, lut(b"A2B1")?, lut(b"A2B2")?];
        let trc = Self::trc(&tags, space, lab)?;
        if tags_of_intents.iter().all(Option::is_none) && trc.is_none() {
            return None;
        }
        // Version 2 display profiles take D50 as their media white, as
        // Little CMS does.
        let white = match tags.xyz(b"wtpt")? {
            Some(_) if version < 4 && &d[12..16] == b"mntr" => D50,
            Some(white) => white,
            None => D50,
        };
        // The chromatic adaptation is read: nine numbers.
        if let Some(chad) = tags.get(b"chad")
            && (chad.get(..4)? != b"sf32" || chad.len() < 8 + 36)
        {
            return None;
        }
        let absolute = [0, 1, 2].map(|i| white[i].checked_div(D50[i]).ok());
        Some(Icc {
            space,
            tags: tags_of_intents,
            trc,
            absolute: [absolute[0]?, absolute[1]?, absolute[2]?],
            to_srgb: to_srgb(D50).ok()?,
        })
    }

    /// The matrix and TRC of RGB, or the gray TRC: none if the tags are
    /// absent, an error if they are malformed.
    fn trc(tags: &Tags, space: Space, lab: bool) -> Option<Option<Path>> {
        let pipeline = match space {
            Space::Rgb => {
                let signatures = [b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"];
                if signatures.iter().any(|s| tags.get(s).is_none()) {
                    return Some(None);
                }
                if lab {
                    return None;
                }
                let [r, g, b] = [b"rXYZ", b"gXYZ", b"bXYZ"].map(|s| tags.xyz(s).flatten());
                let (r, g, b) = (r?, g?, b?);
                let curves = [b"rTRC", b"gTRC", b"bTRC"]
                    .iter()
                    .map(|s| Some(curve_at(tags.get(s)?, 0)?.0))
                    .collect::<Option<Vec<_>>>()?;
                Pipeline::Matrix {
                    curves,
                    matrix: [r[0], g[0], b[0], r[1], g[1], b[1], r[2], g[2], b[2]],
                }
            }
            Space::Gray => match tags.get(b"kTRC") {
                None => return Some(None),
                Some(t) => Pipeline::Gray {
                    curve: curve_at(t, 0)?.0,
                    lab,
                },
            },
            _ => return Some(None),
        };
        Path::new(pipeline, space).map(Some)
    }

    /// The number of components.
    pub fn components(&self) -> usize {
        self.space.components()
    }

    /// Whether the profile is of Lab: its components are `L*a*b*`.
    pub fn is_lab(&self) -> bool {
        self.space == Space::Lab
    }

    /// Whether the profile is of CMYK.
    pub fn is_cmyk(&self) -> bool {
        self.space == Space::Cmyk
    }

    /// The pipeline of an intent: its tag, `A2B0` without it, and the TRC
    /// without both (docs/adr/0066).
    fn path(&self, intent: RenderingIntent) -> &Path {
        let index = match intent {
            RenderingIntent::Perceptual => 0,
            RenderingIntent::RelativeColorimetric | RenderingIntent::AbsoluteColorimetric => 1,
            RenderingIntent::Saturation => 2,
        };
        self.tags[index]
            .as_ref()
            .or(self.tags[0].as_ref())
            .or(self.trc.as_ref())
            .expect("a readable profile has a pipeline")
    }

    pub(super) fn proof_xyz(&self, values: &[Fixed]) -> Result<[Fixed; 3]> {
        let pipeline = &self.path(RenderingIntent::RelativeColorimetric).pipeline;
        match pipeline {
            Pipeline::Lut(lut) => {
                let input;
                let values = if self.space == Space::Lab {
                    input = lut.encode_lab(values.try_into().expect("three Lab components"))?;
                    &input[..]
                } else {
                    values
                };
                lut.eval_with(
                    values,
                    |clut, x| proof::simplex(&clut.grid, &clut.data, x),
                    Curve::eval_for_proof,
                )
            }
            _ => pipeline.eval_with(values, self.space, Curve::eval_for_proof),
        }
    }

    /// The 8-bit sRGB of the components (docs/adr/0066).
    pub fn rgb(&self, values: &[Fixed], rendering: Rendering) -> Result<[u8; 3]> {
        let path = self.path(rendering.intent);
        let mut x = [Fixed::ZERO; 4];
        for (i, out) in x.iter_mut().enumerate().take(self.components()) {
            *out = if self.space == Space::Lab {
                let (low, high) = if i == 0 { (0, 100) } else { (-128, 127) };
                values[i].clamp(Fixed::from_int(low)?, Fixed::from_int(high)?)
            } else {
                clamp_unit(values[i])
            };
        }
        let xyz = path.pipeline.eval(&x[..self.components()], self.space)?;
        let xyz = if rendering.intent == RenderingIntent::AbsoluteColorimetric {
            [
                xyz[0].checked_mul(self.absolute[0])?,
                xyz[1].checked_mul(self.absolute[1])?,
                xyz[2].checked_mul(self.absolute[2])?,
            ]
        } else if rendering.black_point && path.black > Fixed::ZERO {
            // (XYZ − black × D50) / (1 − black): the black of the profile
            // is the black of D50, and the white stays.
            let scale = Fixed::ONE.checked_sub(path.black)?;
            let mut out = [Fixed::ZERO; 3];
            for (i, o) in out.iter_mut().enumerate() {
                *o = xyz[i]
                    .checked_sub(D50[i].checked_mul(path.black)?)?
                    .checked_div(scale)?;
            }
            out
        } else {
            xyz
        };
        let linear = apply(&self.to_srgb, xyz)?;
        Ok(linear.map(encode8))
    }
}

/// The linear values where the 8-bit sRGB steps up: the linear value of
/// `(k + 1/2) / 255` for k from 0 to 254 (IEC 61966-2-1).
fn thresholds() -> &'static [Fixed] {
    static THRESHOLDS: OnceLock<Vec<Fixed>> = OnceLock::new();
    THRESHOLDS.get_or_init(|| {
        (0..255)
            .map(|k| {
                let v = ratio(2 * k + 1, 510);
                if v <= ratio(4045, 100_000) {
                    v.checked_div(ratio(1292, 100))
                } else {
                    v.checked_add(ratio(55, 1000))
                        .and_then(|v| v.checked_div(ratio(1055, 1000)))
                        .and_then(|base| math::pow(base, ratio(12, 5)))
                }
                .expect("the thresholds are within range")
            })
            .collect()
    })
}

/// The 8-bit sRGB of a linear value: the step whose range holds it.
pub(super) fn encode8(c: Fixed) -> u8 {
    thresholds().partition_point(|&t| t <= c) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode8_rounds_the_srgb_transfer() {
        for k in 0..=255i64 {
            let v = ratio(k, 255);
            let linear = if v <= ratio(4045, 100_000) {
                v.checked_div(ratio(1292, 100)).unwrap()
            } else {
                math::pow(
                    v.checked_add(ratio(55, 1000))
                        .unwrap()
                        .checked_div(ratio(1055, 1000))
                        .unwrap(),
                    ratio(12, 5),
                )
                .unwrap()
            };
            assert_eq!(encode8(linear), k as u8);
        }
        assert_eq!(encode8(Fixed::from_int(-1).unwrap()), 0);
        assert_eq!(encode8(Fixed::from_int(2).unwrap()), 255);
    }

    #[test]
    fn a_table_curve_interpolates() {
        let curve = Curve::table(vec![0, 65535, 0]);
        assert_eq!(curve.eval(ratio(1, 4)).unwrap(), ratio(1, 2));
        assert_eq!(curve.eval(ratio(1, 2)).unwrap(), Fixed::ONE);
        assert_eq!(curve.eval(Fixed::ONE).unwrap(), Fixed::ZERO);
    }

    #[test]
    fn a_16_bit_value_is_its_nearest_fraction() {
        for v in 0..=u16::MAX {
            assert_eq!(unit16(v), div_round(i128::from(v) << 32, 65535));
        }
    }

    #[test]
    fn a_curve_at_8_bit_samples_is_the_curve() {
        let curve = Curve::new(Shape::Power(ratio(22, 10))).unwrap();
        for k in 0..256 {
            let x = byte_unit(k);
            assert_eq!(curve.eval(x).unwrap(), curve.shape.eval(x).unwrap());
        }
    }

    #[test]
    fn a_clut_interpolates_each_input() {
        // Two inputs, 2 × 2 points: the first output is the first input,
        // the second the second, the third their product.
        let data = [0, 0, 0, 0, 65535, 0, 65535, 0, 0, 65535, 65535, 65535].to_vec();
        let clut = Clut {
            grid: vec![2, 2],
            data,
        };
        let v = clut.eval(&[ratio(1, 4), ratio(1, 2)]).unwrap();
        assert_eq!(v, [ratio(1, 4), ratio(1, 2), ratio(1, 8)]);
    }
}

mod bounds;
pub(super) mod proof;
