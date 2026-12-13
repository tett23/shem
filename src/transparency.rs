//! The arithmetic of transparency (docs/adr/0073): the components and the
//! opacities from 0 to 65535, the blend modes, and the compositing of a
//! source over a backdrop (ISO 32000-2 11.3).
//!
//! The products and the quotients are exact in u64 (or i128 where a sign
//! or a cube needs it) and rounded once to the nearest, ties to even.

use crate::fixed::{Fixed, div_round, isqrt};

/// The value of 1: a whole component or a whole opacity.
pub const ONE: u16 = u16::MAX;
const M: i128 = ONE as i128;

/// `n / d` rounded to the nearest, ties to even, for `d > 0`.
fn div(n: i128, d: i128) -> i128 {
    div_round(n, d)
}

/// An 8-bit component, coverage or opacity as 0 to 65535: `v × 257`.
pub fn from_u8(v: u8) -> u16 {
    u16::from(v) * 257
}

/// A value of 0 to 65535 as 8 bits: `div_round(v × 255, 65535)`.
pub fn to_u8(v: u16) -> u8 {
    div(i128::from(v) * 255, M) as u8
}

/// A number of PDF from 0 to 1 (clamped) as 0 to 65535:
/// `round(q × 65535)`, ties to even.
pub fn from_fixed(q: Fixed) -> u16 {
    let q = q.clamp(Fixed::ZERO, Fixed::ONE);
    div(i128::from(q.raw()) * M, 1 << 32) as u16
}

/// A value of 0 to 65535 as a number of PDF from 0 to 1.
pub fn to_fixed(v: u16) -> Fixed {
    Fixed::from_raw(div(i128::from(v) << 32, M) as i64)
}

/// The product of two values: `div_round(a × b, 65535)`.
pub fn mul(a: u16, b: u16) -> u16 {
    div(i128::from(a) * i128::from(b), M) as u16
}

/// The blend modes (ISO 32000-2 11.3.5): the twelve separable ones and the
/// four non-separable ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// The mode of a name; `Compatible` is `Normal`.
    pub fn from_name(name: &[u8]) -> Option<BlendMode> {
        Some(match name {
            b"Normal" | b"Compatible" => BlendMode::Normal,
            b"Multiply" => BlendMode::Multiply,
            b"Screen" => BlendMode::Screen,
            b"Overlay" => BlendMode::Overlay,
            b"Darken" => BlendMode::Darken,
            b"Lighten" => BlendMode::Lighten,
            b"ColorDodge" => BlendMode::ColorDodge,
            b"ColorBurn" => BlendMode::ColorBurn,
            b"HardLight" => BlendMode::HardLight,
            b"SoftLight" => BlendMode::SoftLight,
            b"Difference" => BlendMode::Difference,
            b"Exclusion" => BlendMode::Exclusion,
            b"Hue" => BlendMode::Hue,
            b"Saturation" => BlendMode::Saturation,
            b"Color" => BlendMode::Color,
            b"Luminosity" => BlendMode::Luminosity,
            _ => return None,
        })
    }

    /// Whether the mode blends each component alone.
    pub fn separable(self) -> bool {
        !matches!(
            self,
            BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity
        )
    }
}

/// `B(cb, cs)` of a separable mode for one component.
pub fn blend_component(mode: BlendMode, cb: u16, cs: u16) -> u16 {
    let (b, s) = (i128::from(cb), i128::from(cs));
    let multiply = |b: i128, s: i128| div(b * s, M);
    let screen = |b: i128, s: i128| b + s - div(b * s, M);
    let hard_light = |b: i128, s: i128| {
        if 2 * s <= M {
            multiply(b, 2 * s)
        } else {
            screen(b, 2 * s - M)
        }
    };
    let v = match mode {
        BlendMode::Multiply => multiply(b, s),
        BlendMode::Screen => screen(b, s),
        BlendMode::Overlay => hard_light(s, b),
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::ColorDodge if b == 0 => 0,
        BlendMode::ColorDodge if s == M => M,
        BlendMode::ColorDodge => div(b * M, M - s).min(M),
        BlendMode::ColorBurn if b == M => M,
        BlendMode::ColorBurn if s == 0 => 0,
        BlendMode::ColorBurn => M - div((M - b) * M, s).min(M),
        BlendMode::HardLight => hard_light(b, s),
        BlendMode::SoftLight => soft_light(b, s),
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Exclusion => b + s - div(2 * b * s, M),
        _ => s,
    };
    v.clamp(0, M) as u16
}

/// `SoftLight`: `cb − (1 − 2cs) cb (1 − cb)` for `cs ≤ 1/2`, else
/// `cb + (2cs − 1)(D(cb) − cb)`, with `D(x) = ((16x − 12)x + 4)x` for
/// `x ≤ 1/4` and `√x` above. The polynomial is exact; the square root is
/// taken in 2^−16 units of a component, by the integer square root.
fn soft_light(b: i128, s: i128) -> i128 {
    if 2 * s <= M {
        return b - div((M - 2 * s) * b * (M - b), M * M);
    }
    if 4 * b <= M {
        // D(x) · M = (16 b² − 12 b M + 4 M²) b / M².
        let d = (16 * b * b - 12 * b * M + 4 * M * M) * b;
        return div(b * M * M * M + (2 * s - M) * (d - b * M * M), M * M * M);
    }
    // √(b / M) · M · 2^16, rounded down.
    let root = isqrt((b * M) as u128 * (1 << 32)) as i128;
    div(
        b * M * (1 << 16) + (2 * s - M) * (root - (b << 16)),
        M << 16,
    )
}

/// The scale of the components in the non-separable modes: 2^−20 of a
/// unit of a component.
const SHIFT: u32 = 20;

type Wide = [i128; 3];

/// `Lum(C) = 0.30 R + 0.59 G + 0.11 B`.
fn lum(c: Wide) -> i128 {
    div(30 * c[0] + 59 * c[1] + 11 * c[2], 100)
}

/// `ClipColor` (ISO 32000-2 11.3.5.3): the minimum and the maximum are those
/// of the color given.
fn clip_color(c: Wide) -> Wide {
    let one = M << SHIFT;
    let l = lum(c);
    let n = c.iter().copied().min().unwrap_or(0);
    let x = c.iter().copied().max().unwrap_or(0);
    let c = if n < 0 && l != n {
        c.map(|v| l + div((v - l) * l, l - n))
    } else {
        c
    };
    if x > one && x != l {
        c.map(|v| l + div((v - l) * (one - l), x - l))
    } else {
        c
    }
}

fn set_lum(c: Wide, l: i128) -> Wide {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}

fn sat(c: Wide) -> i128 {
    c.iter().copied().max().unwrap_or(0) - c.iter().copied().min().unwrap_or(0)
}

/// `SetSat`: the maximum becomes `s`, the minimum 0, and the middle in
/// proportion.
fn set_sat(c: Wide, s: i128) -> Wide {
    let mut order = [0, 1, 2];
    order.sort_by_key(|&i| c[i]);
    let [lo, mid, hi] = order;
    let mut out = [0; 3];
    if c[hi] > c[lo] {
        out[mid] = div((c[mid] - c[lo]) * s, c[hi] - c[lo]);
        out[hi] = s;
    }
    out
}

/// `B(Cb, Cs)` of a blend mode for the three components.
pub fn blend(mode: BlendMode, cb: [u16; 3], cs: [u16; 3]) -> [u16; 3] {
    if mode.separable() {
        return [0, 1, 2].map(|i| blend_component(mode, cb[i], cs[i]));
    }
    let wide = |c: [u16; 3]| c.map(|v| i128::from(v) << SHIFT);
    let (b, s) = (wide(cb), wide(cs));
    let c = match mode {
        BlendMode::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        BlendMode::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        BlendMode::Color => set_lum(s, lum(b)),
        _ => set_lum(b, lum(s)),
    };
    c.map(|v| div(v, 1 << SHIFT).clamp(0, M) as u16)
}

/// A pixel of a transparency group: its color and its opacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pixel {
    pub color: [u16; 3],
    pub alpha: u16,
}

/// Normal source-over compositing, for RGB or process ink components.
pub(crate) fn composite_normal<const N: usize>(
    backdrop: [u16; N],
    backdrop_alpha: u16,
    source: [u16; N],
    source_alpha: u16,
) -> ([u16; N], u16) {
    if source_alpha == 0 {
        return (backdrop, backdrop_alpha);
    }
    let result_alpha = union(backdrop_alpha, source_alpha);
    let a = i128::from(source_alpha);
    let ar = i128::from(result_alpha);
    let color = std::array::from_fn(|i| {
        div(
            (ar - a) * i128::from(backdrop[i]) + a * i128::from(source[i]),
            ar,
        ) as u16
    });
    (color, result_alpha)
}

/// The basic compositing (ISO 32000-2 11.3.3) of a source of color `cs`
/// and opacity `alpha` over a backdrop: `αr = αb + αs − αb αs` and
/// `Cr = (1 − αs/αr) Cb + αs/αr ((1 − αb) Cs + αb B(Cb, Cs))`, each
/// component rounded once.
pub fn composite(backdrop: Pixel, cs: [u16; 3], alpha: u16, mode: BlendMode) -> Pixel {
    if mode == BlendMode::Normal {
        let (color, alpha) = composite_normal(backdrop.color, backdrop.alpha, cs, alpha);
        return Pixel { color, alpha };
    }
    if alpha == 0 {
        return backdrop;
    }
    let (ab, a) = (i128::from(backdrop.alpha), i128::from(alpha));
    let ar = ab + a - div(ab * a, M);
    let blended = blend(mode, backdrop.color, cs);
    let color = [0, 1, 2].map(|i| {
        let (b, s, bl) = (
            i128::from(backdrop.color[i]),
            i128::from(cs[i]),
            i128::from(blended[i]),
        );
        let n = (ar - a) * b * M + a * ((M - ab) * s + ab * bl);
        div(n, ar * M).clamp(0, M) as u16
    });
    Pixel {
        color,
        alpha: ar as u16,
    }
}

/// [`composite`] over an opaque backdrop, as on the page: the color.
pub fn composite_over_page(cb: [u16; 3], cs: [u16; 3], alpha: u16, mode: BlendMode) -> [u16; 3] {
    composite(
        Pixel {
            color: cb,
            alpha: ONE,
        },
        cs,
        alpha,
        mode,
    )
    .color
}

/// The compositing of an object of a knockout group (ISO 32000-2 11.3.7.3):
/// with shape `shape` and opacity `alpha`, over the initial backdrop
/// `initial` in place of the result so far `previous`:
/// `αr = (1 − fs) αp + (fs − αs) α0 + αs` and
/// `αr Cr = (1 − fs) αp Cp + (fs − αs) α0 C0 + αs ((1 − α0) Cs + α0 B(C0, Cs))`.
pub fn knockout(
    previous: Pixel,
    initial: Pixel,
    cs: [u16; 3],
    shape: u16,
    alpha: u16,
    mode: BlendMode,
) -> Pixel {
    if shape == 0 {
        return previous;
    }
    let (f, a) = (i128::from(shape), i128::from(alpha.min(shape)));
    let (ap, a0) = (i128::from(previous.alpha), i128::from(initial.alpha));
    let kept = div((M - f) * ap, M);
    let behind = div((f - a) * a0, M);
    let ar = kept + behind + a;
    if ar == 0 {
        return Pixel::default();
    }
    let blended = blend(mode, initial.color, cs);
    let color = [0, 1, 2].map(|i| {
        let source = div(
            a * ((M - a0) * i128::from(cs[i]) + a0 * i128::from(blended[i])),
            M,
        );
        let n =
            kept * i128::from(previous.color[i]) + behind * i128::from(initial.color[i]) + source;
        div(n, ar).clamp(0, M) as u16
    });
    Pixel {
        color,
        alpha: ar as u16,
    }
}

/// The union of two shapes or opacities: `a + b − a b`.
pub fn union(a: u16, b: u16) -> u16 {
    let (a, b) = (i128::from(a), i128::from(b));
    (a + b - div(a * b, M)) as u16
}

/// The color of a non-isolated group without its backdrop
/// (ISO 32000-2 11.4.8): `C = Cn + (Cn − C0)(α0/αg − α0)`, where `αg` is
/// the opacity of the group alone, not 0.
pub fn remove_backdrop(cn: [u16; 3], initial: Pixel, group_alpha: u16) -> [u16; 3] {
    let (a0, ag) = (i128::from(initial.alpha), i128::from(group_alpha));
    [0, 1, 2].map(|i| {
        let (c, c0) = (i128::from(cn[i]), i128::from(initial.color[i]));
        (c + div((c - c0) * a0 * (M - ag), ag * M)).clamp(0, M) as u16
    })
}

/// The luminosity of a color for a soft mask: `0.30 R + 0.59 G + 0.11 B`
/// with the weights 30, 59 and 11 hundredths.
pub fn luminosity(c: [u16; 3]) -> u16 {
    div(
        30 * i128::from(c[0]) + 59 * i128::from(c[1]) + 11 * i128::from(c[2]),
        100,
    ) as u16
}

#[cfg(test)]
mod tests;
