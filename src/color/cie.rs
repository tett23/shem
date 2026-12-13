//! CIE-based color spaces: CalGray, CalRGB and Lab (ISO 32000-2 8.6.5,
//! docs/adr/0065).
//!
//! A color becomes CIE XYZ under the white point of its space, goes to
//! the D65 white by the Bradford adaptation, and becomes sRGB by the
//! matrix and the transfer of IEC 61966-2-1, all in fixed-point numbers.

use crate::error::{Error, Result};
use crate::fixed::{Fixed, math, round_shift};
use crate::pdf::{Dict, Document, Object};

/// `num / den` as a Q32.32 constant, rounded to the nearest.
pub(super) const fn ratio(num: i64, den: i64) -> Fixed {
    let n = (num as i128) << 32;
    let d = den as i128;
    let q = if n >= 0 {
        (2 * n + d) / (2 * d)
    } else {
        -((-2 * n + d) / (2 * d))
    };
    Fixed::from_raw(q as i64)
}

pub(super) type Matrix3 = [Fixed; 9];

/// The Bradford matrix from XYZ to the cone responses.
const BRADFORD: Matrix3 = [
    ratio(8951, 10000),
    ratio(2664, 10000),
    ratio(-1614, 10000),
    ratio(-7502, 10000),
    ratio(17135, 10000),
    ratio(367, 10000),
    ratio(389, 10000),
    ratio(-685, 10000),
    ratio(10296, 10000),
];

/// The inverse of [`BRADFORD`].
const BRADFORD_INVERSE: Matrix3 = [
    ratio(9_869_929, 10_000_000),
    ratio(-1_470_543, 10_000_000),
    ratio(1_599_627, 10_000_000),
    ratio(4_323_053, 10_000_000),
    ratio(5_183_603, 10_000_000),
    ratio(492_912, 10_000_000),
    ratio(-85_287, 10_000_000),
    ratio(400_428, 10_000_000),
    ratio(9_684_867, 10_000_000),
];

/// The D65 white of sRGB (IEC 61966-2-1).
const D65: [Fixed; 3] = [ratio(9505, 10000), Fixed::ONE, ratio(10890, 10000)];

/// The matrix from XYZ of the D65 white to linear sRGB (IEC 61966-2-1).
const SRGB_FROM_XYZ: Matrix3 = [
    ratio(32406, 10000),
    ratio(-15372, 10000),
    ratio(-4986, 10000),
    ratio(-9689, 10000),
    ratio(18758, 10000),
    ratio(415, 10000),
    ratio(557, 10000),
    ratio(-2040, 10000),
    ratio(10570, 10000),
];

/// The transfer of sRGB of a linear component of `[0, 1]`:
/// `12.92 c` up to 0.0031308, else `1.055 c^(1/2.4) − 0.055`.
pub fn srgb_encode(c: Fixed) -> Result<Fixed> {
    let c = c.clamp(Fixed::ZERO, Fixed::ONE);
    if c <= ratio(31308, 10_000_000) {
        return c.checked_mul(ratio(1292, 100));
    }
    ratio(1055, 1000)
        .checked_mul(math::pow(c, ratio(5, 12))?)?
        .checked_sub(ratio(55, 1000))
}

/// The sum of three products, rounded once.
pub(super) fn dot(a: &[Fixed], b: [Fixed; 3]) -> Result<Fixed> {
    let sum = a
        .iter()
        .zip(b)
        .map(|(&x, y)| i128::from(x.raw()) * i128::from(y.raw()))
        .sum::<i128>();
    Fixed::from_wide(round_shift(sum, 32))
}

pub(super) fn apply(m: &Matrix3, v: [Fixed; 3]) -> Result<[Fixed; 3]> {
    Ok([dot(&m[0..3], v)?, dot(&m[3..6], v)?, dot(&m[6..9], v)?])
}

/// The product `a × b` of two matrices.
fn product(a: &Matrix3, b: &Matrix3) -> Result<Matrix3> {
    let column = |j: usize| [b[j], b[3 + j], b[6 + j]];
    let mut out = [Fixed::ZERO; 9];
    for (i, cell) in out.iter_mut().enumerate() {
        *cell = dot(&a[3 * (i / 3)..3 * (i / 3) + 3], column(i % 3))?;
    }
    Ok(out)
}

/// The matrix from XYZ under `white` to linear sRGB: the Bradford
/// adaptation to D65, then the matrix of sRGB.
pub(super) fn to_srgb(white: [Fixed; 3]) -> Result<Matrix3> {
    product(&SRGB_FROM_XYZ, &adapt(white, D65)?)
}

fn adapt(white: [Fixed; 3], destination: [Fixed; 3]) -> Result<Matrix3> {
    let source = apply(&BRADFORD, white)?;
    let target = apply(&BRADFORD, destination)?;
    let scale = [0, 1, 2].map(|i| target[i].checked_div(source[i]));
    let [s0, s1, s2] = scale;
    let (s0, s1, s2) = (s0?, s1?, s2?);
    let diagonal = [
        s0,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::ZERO,
        s1,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::ZERO,
        s2,
    ];
    product(&BRADFORD_INVERSE, &product(&diagonal, &BRADFORD)?)
}

/// Output encodings for a soft-proof image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplaySpace {
    #[default]
    Srgb,
    DisplayP3,
}

pub(crate) struct DisplayTransform(pub(crate) Matrix3);

impl DisplayTransform {
    pub(crate) fn new(space: DisplaySpace) -> Result<Self> {
        // D65 XYZ to linear Display P3 (CSS Color Module Level 4,
        // sample XYZ_to_lin_P3 conversion).
        const DISPLAY_P3_FROM_XYZ: Matrix3 = [
            ratio(446124, 178915),
            ratio(-333277, 357830),
            ratio(-72051, 178915),
            ratio(-14852, 17905),
            ratio(63121, 35810),
            ratio(423, 17905),
            ratio(11844, 330415),
            ratio(-50337, 660830),
            ratio(316169, 330415),
        ];
        let white = super::icc::D50;
        let matrix = match space {
            DisplaySpace::Srgb => to_srgb(white)?,
            DisplaySpace::DisplayP3 => product(&DISPLAY_P3_FROM_XYZ, &adapt(white, D65)?)?,
        };
        Ok(Self(matrix))
    }

    pub(crate) fn rgb(&self, xyz: [Fixed; 3]) -> Result<[u8; 3]> {
        Ok(apply(&self.0, xyz)?.map(super::icc::encode8))
    }
}

/// Decodes sRGB to the D50 media-relative PCS used for proofing.
pub(super) fn srgb_xyz(input: [Fixed; 3]) -> Result<[Fixed; 3]> {
    const XYZ_FROM_SRGB: Matrix3 = [
        ratio(4124564, 10_000_000),
        ratio(3575761, 10_000_000),
        ratio(1804375, 10_000_000),
        ratio(2126729, 10_000_000),
        ratio(7151522, 10_000_000),
        ratio(721750, 10_000_000),
        ratio(193339, 10_000_000),
        ratio(1191920, 10_000_000),
        ratio(9503041, 10_000_000),
    ];
    let [r, g, b] = input.map(srgb_decode);
    apply(
        &adapt(D65, super::icc::D50)?,
        apply(&XYZ_FROM_SRGB, [r?, g?, b?])?,
    )
}

/// Converts an encoded sRGB component to linear light.
pub(crate) fn srgb_decode(value: Fixed) -> Result<Fixed> {
    let value = value.clamp(Fixed::ZERO, Fixed::ONE);
    if value <= ratio(4045, 100_000) {
        value.checked_div(ratio(1292, 100))
    } else {
        let base = value
            .checked_add(ratio(55, 1000))?
            .checked_div(ratio(1055, 1000))?;
        super::icc::proof::rational_power(base, 12, 5)
    }
}

/// The XYZ of `L*a*b*` under `white` (CIE 15).
pub(super) fn lab_xyz([l, a, b]: [Fixed; 3], white: [Fixed; 3]) -> Result<[Fixed; 3]> {
    let m = l
        .checked_add(Fixed::from_int(16)?)?
        .checked_div(Fixed::from_int(116)?)?;
    let fl = m.checked_add(a.checked_div(Fixed::from_int(500)?)?)?;
    let fn_ = m.checked_sub(b.checked_div(Fixed::from_int(200)?)?)?;
    let g = |x: Fixed| -> Result<Fixed> {
        if x >= ratio(6, 29) {
            x.checked_mul(x)?.checked_mul(x)
        } else {
            ratio(108, 841).checked_mul(x.checked_sub(ratio(4, 29))?)
        }
    };
    Ok([
        white[0].checked_mul(g(fl)?)?,
        g(m)?,
        white[2].checked_mul(g(fn_)?)?,
    ])
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Family {
    Gray { gamma: Fixed },
    Rgb { gamma: [Fixed; 3], matrix: Matrix3 },
    Lab { range: [Fixed; 4] },
}

/// A CIE-based color space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cie {
    family: Family,
    white: [Fixed; 3],
    to_srgb: Matrix3,
}

fn malformed(key: &str) -> Error {
    Error::new(format!("malformed {key} of a CIE-based color space"))
}

fn numbers<const N: usize>(doc: &Document, dict: &Dict, key: &str) -> Result<Option<[Fixed; N]>> {
    match doc.get(dict, key)? {
        None => Ok(None),
        Some(Object::Array(a)) => {
            let v = a
                .iter()
                .map(|v| doc.number(v))
                .collect::<Result<Vec<_>>>()?;
            v.try_into().map(Some).map_err(|_| malformed(key))
        }
        Some(_) => Err(malformed(key)),
    }
}

impl Cie {
    /// Reads `[/CalGray dict]`, `[/CalRGB dict]` or `[/Lab dict]`.
    pub fn load(doc: &Document, family: &[u8], params: &Object) -> Result<Cie> {
        let Object::Dict(dict) = doc.resolve(params)? else {
            return Err(malformed("dictionary"));
        };
        let white =
            numbers::<3>(doc, &dict, "WhitePoint")?.ok_or_else(|| malformed("WhitePoint"))?;
        if !(white[0] > Fixed::ZERO && white[1] == Fixed::ONE && white[2] > Fixed::ZERO) {
            return Err(malformed("WhitePoint"));
        }
        // The black point is read and not used.
        numbers::<3>(doc, &dict, "BlackPoint")?;
        let family = match family {
            b"CalGray" => Family::Gray {
                gamma: match doc.get(&dict, "Gamma")? {
                    Some(g) => doc.number(&g)?,
                    None => Fixed::ONE,
                },
            },
            b"CalRGB" => Family::Rgb {
                gamma: numbers(doc, &dict, "Gamma")?.unwrap_or([Fixed::ONE; 3]),
                matrix: numbers(doc, &dict, "Matrix")?.unwrap_or([
                    Fixed::ONE,
                    Fixed::ZERO,
                    Fixed::ZERO,
                    Fixed::ZERO,
                    Fixed::ONE,
                    Fixed::ZERO,
                    Fixed::ZERO,
                    Fixed::ZERO,
                    Fixed::ONE,
                ]),
            },
            _ => {
                let (low, high) = (Fixed::from_int(-100)?, Fixed::from_int(100)?);
                let range = numbers(doc, &dict, "Range")?.unwrap_or([low, high, low, high]);
                if range[0] > range[1] || range[2] > range[3] {
                    return Err(malformed("Range"));
                }
                Family::Lab { range }
            }
        };
        Ok(Cie {
            family,
            white,
            to_srgb: to_srgb(white)?,
        })
    }

    pub fn components(&self) -> usize {
        match self.family {
            Family::Gray { .. } => 1,
            _ => 3,
        }
    }

    /// The range of each component.
    pub fn ranges(&self) -> Vec<[Fixed; 2]> {
        match self.family {
            Family::Lab { range } => vec![
                [Fixed::ZERO, Fixed::from_raw(100 << 32)],
                [range[0], range[1]],
                [range[2], range[3]],
            ],
            _ => vec![[Fixed::ZERO, Fixed::ONE]; self.components()],
        }
    }

    /// The XYZ of the components under the white point.
    fn xyz(&self, v: &[Fixed]) -> Result<[Fixed; 3]> {
        self.xyz_with(v, math::pow)
    }

    fn xyz_with(
        &self,
        v: &[Fixed],
        power: fn(Fixed, Fixed) -> Result<Fixed>,
    ) -> Result<[Fixed; 3]> {
        let unit = |x: Fixed| x.clamp(Fixed::ZERO, Fixed::ONE);
        match &self.family {
            Family::Gray { gamma } => {
                let a = power(unit(v[0]), *gamma)?;
                Ok([
                    self.white[0].checked_mul(a)?,
                    a,
                    self.white[2].checked_mul(a)?,
                ])
            }
            Family::Rgb { gamma, matrix } => {
                let abc = [0, 1, 2].map(|i| power(unit(v[i]), gamma[i]));
                let [a, b, c] = abc;
                let abc = [a?, b?, c?];
                // X = XA A + XB B + XC C, and so on.
                let column = |k: usize| [matrix[k], matrix[3 + k], matrix[6 + k]];
                Ok([
                    dot(&column(0), abc)?,
                    dot(&column(1), abc)?,
                    dot(&column(2), abc)?,
                ])
            }
            Family::Lab { range } => {
                let l = v[0].clamp(Fixed::ZERO, Fixed::from_int(100)?);
                let a = v[1].clamp(range[0], range[1]);
                let b = v[2].clamp(range[2], range[3]);
                lab_xyz([l, a, b], self.white)
            }
        }
    }

    pub(super) fn proof_xyz(&self, values: &[Fixed]) -> Result<[Fixed; 3]> {
        apply(
            &adapt(self.white, super::icc::D50)?,
            self.xyz_with(values, |base, exponent| {
                super::icc::proof::rational_power(base, exponent.raw(), 1 << 32)
            })?,
        )
    }

    /// The 8-bit sRGB of the components.
    pub fn rgb(&self, v: &[Fixed]) -> Result<[u8; 3]> {
        let linear = apply(&self.to_srgb, self.xyz(v)?)?;
        let [r, g, b] = linear.map(|c| srgb_encode(c).map(super::component));
        Ok([r?, g?, b?])
    }
}

pub(crate) fn display_p3_profile_data() -> Result<(Matrix3, Matrix3, [Fixed; 3])> {
    const XYZ_FROM_DISPLAY_P3: Matrix3 = [
        ratio(608311, 1250200),
        ratio(189793, 714400),
        ratio(198249, 1000160),
        ratio(35783, 156275),
        ratio(247089, 357200),
        ratio(198249, 2500400),
        Fixed::ZERO,
        ratio(32229, 714400),
        ratio(5220557, 5000800),
    ];
    let d50 = super::icc::D50;
    let adaptation = adapt(D65, d50)?;
    Ok((product(&adaptation, &XYZ_FROM_DISPLAY_P3)?, adaptation, d50))
}
