//! Separation of sampled process-color images, before RGB conversion.

use super::{
    IMAGE, Mapping, Mask, MaskEntry, Samples, bits_per_component, check_keys, corners,
    decode_pairs, dimensions, image_mask, jpx, key_mask_samples, opacity_at_centers, packed,
    sample_mask, samples, soft_mask,
};
use crate::color::{ColorSpace, Device, ProofProfile};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round};
use crate::pdf::{Document, Stream};
use crate::transparency::from_fixed;
use std::collections::HashMap;

/// The most colors that the conversion of an image remembers
/// (docs/adr/0141).
const MAX_CONVERTED: usize = 1 << 20;

/// The pixels converted between two checks of [`crate::stop`].
const PIXELS_PER_CHECK: usize = 1 << 10;

/// Converted colors by their raw samples, never iterated (docs/adr/0141).
struct Converted {
    inks: HashMap<u64, [u16; 4]>,
    limit: usize,
}

impl Converted {
    fn new(limit: usize) -> Self {
        Self {
            inks: HashMap::new(),
            limit,
        }
    }

    /// The ink of `key`, converted at most once while the table has room.
    /// A color that has no room, or no memory, is converted again each time.
    fn ink(&mut self, key: u64, convert: impl FnOnce() -> Result<[u16; 4]>) -> Result<[u16; 4]> {
        if let Some(&ink) = self.inks.get(&key) {
            return Ok(ink);
        }
        let ink = convert()?;
        if self.inks.len() < self.limit && self.inks.try_reserve(1).is_ok() {
            self.inks.insert(key, ink);
        }
        Ok(ink)
    }
}

/// The inks of `count` pixels in order, whose samples `raw(pixel, component)`
/// from 0 to `raw_max` map to `ranges`. `convert` takes the components of a
/// color that `converted` does not hold.
fn convert_pixels(
    count: usize,
    raw: impl Fn(usize, usize) -> u32,
    raw_max: i128,
    ranges: &[[Fixed; 2]],
    mut converted: Converted,
    mut convert: impl FnMut(&[Fixed]) -> Result<[u16; 4]>,
) -> Result<Vec<[u16; 4]>> {
    let mut inks = Vec::new();
    inks.try_reserve_exact(count)
        .map_err(|_| Error::new("the separated image is too large"))?;
    let mut components = [Fixed::ZERO; 4];
    for i in 0..count {
        if i % PIXELS_PER_CHECK == 0 {
            crate::stop::check()?;
        }
        // At most four components of at most 16 bits.
        let key = (0..ranges.len()).fold(0, |key, k| key | u64::from(raw(i, k)) << (16 * k));
        inks.push(converted.ink(key, || {
            for (k, &[lo, hi]) in ranges.iter().enumerate() {
                let sample = i128::from((key >> (16 * k)) & 0xffff);
                let l = i128::from(lo.raw());
                let h = i128::from(hi.raw());
                components[k] =
                    Fixed::from_wide(div_round(l * raw_max + sample * (h - l), raw_max))?;
            }
            convert(&components[..ranges.len()])
        })?);
    }
    Ok(inks)
}

/// 16-bit CMYK samples with the image's opacity in its own grid.
pub(crate) struct ContoneImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    inks: Vec<[u16; 4]>,
    mask: Option<Mask>,
    sample_opacity: Option<Vec<u8>>,
}

impl ContoneImage {
    pub(crate) fn load(
        doc: &Document,
        stream: &Stream,
        space: ColorSpace,
        profile: &ProofProfile,
    ) -> Result<Self> {
        let dict = &stream.dict;
        if jpx::uses_jpx(doc, dict) {
            return Err(Error::new(
                "unsupported in page separations: JPX sample conversion",
            ));
        }
        if has_spot(&space) {
            return Err(Error::new(
                "unsupported in page separations: sampled spot colors",
            ));
        }
        check_keys(dict, IMAGE)?;
        let n = space.components();
        let (width, height) = dimensions(doc, dict, n)?;
        let filters = crate::pdf::filter::Filters::from_dict(dict, |o| doc.resolve(o), true)?;
        let allowed: &[i64] = if filters.is_jpeg() {
            &[2, 4, 8, 12, 16]
        } else {
            &[1, 2, 4, 8, 16]
        };
        let bits = bits_per_component(doc, dict, allowed)?;
        let samples = samples(&filters, stream, width, height, n, bits)?;
        let raw_bits = match &samples {
            Samples::Packed { bits, .. } => *bits,
            Samples::Jpeg(_) => 8,
        };
        let raw_max = (1i128 << raw_bits) - 1;
        let row_bytes = (width * n * raw_bits as usize).div_ceil(8);
        let raw = |i: usize, k: usize| match &samples {
            Samples::Packed { data, bits } => {
                let (y, x) = (i / width, i % width);
                packed(&data[y * row_bytes..], x * n + k, *bits)
            }
            Samples::Jpeg(data) => u32::from(data[i * n + k]),
        };
        let mask = match soft_mask(doc, dict)? {
            Some((_, Some(_))) => {
                return Err(Error::new(
                    "unsupported in page separations: an image SMask with Matte",
                ));
            }
            Some((mask, None)) => Some(mask),
            None => match image_mask(doc, dict, n)? {
                Some(MaskEntry::Stencil(mask)) => Some(mask),
                Some(MaskEntry::Key(ranges)) => Some(key_mask_samples(
                    &ranges, width, height, n, &samples, row_bytes,
                )),
                None => None,
            },
        };
        let sample_opacity = mask
            .as_ref()
            .filter(|mask| (mask.width, mask.height) != (width, height))
            .map(|mask| opacity_at_centers(mask, width, height));
        let ranges = decode_pairs(doc, dict, n)?.unwrap_or_else(|| {
            if matches!(space, ColorSpace::Indexed(_)) {
                vec![[Fixed::ZERO, Fixed::from_raw((raw_max as i64) << 32)]]
            } else {
                space.ranges()
            }
        });
        let inks = convert_pixels(
            width * height,
            raw,
            raw_max,
            &ranges,
            Converted::new(MAX_CONVERTED),
            |components| separation_sample(&space, components, profile),
        )?;
        Ok(Self {
            width,
            height,
            inks,
            mask,
            sample_opacity,
        })
    }

    pub(crate) fn mapping(&self, ctm: &crate::fixed::Matrix) -> Result<Option<Mapping>> {
        Mapping::new(
            ctm,
            self.width,
            self.height,
            self.mask.as_ref().map(|m| (m.width, m.height)),
        )
    }

    pub(crate) fn sample_uv(
        &self,
        u: i128,
        v: i128,
        mask_uv: Option<(i128, i128)>,
    ) -> ([u16; 4], u8) {
        let (i0, i1, j0, j1, fx, fy) = corners(u, v, self.width, self.height);
        let indices = [
            j0 * self.width + i0,
            j0 * self.width + i1,
            j1 * self.width + i0,
            j1 * self.width + i1,
        ];
        let (fx, fy) = (fx as u64, fy as u64);
        let (gx, gy) = ((1 << 16) - fx, (1 << 16) - fy);
        let plain = [gx * gy, fx * gy, gx * fy, fx * fy];
        let mut weights = plain;
        if let Some(opacity) = self
            .sample_opacity
            .as_deref()
            .or_else(|| self.mask.as_ref().map(|m| m.alpha.as_slice()))
        {
            for (index, weight) in indices.into_iter().zip(&mut weights) {
                *weight *= u64::from(opacity[index]);
            }
        }
        let mut total: u64 = weights.iter().sum();
        if total == 0 {
            weights = plain;
            total = 1 << 32;
        }
        let color = [0, 1, 2, 3].map(|k| {
            let sum: u64 = indices
                .into_iter()
                .zip(weights)
                .map(|(index, weight)| u64::from(self.inks[index][k]) * weight)
                .sum();
            div_round(i128::from(sum), i128::from(total)) as u16
        });
        let opacity = match (&self.mask, mask_uv) {
            (Some(mask), Some((mu, mv))) => sample_mask(mask, mu, mv),
            _ => 255,
        };
        (color, opacity)
    }

    #[allow(dead_code)]
    pub(crate) fn sample(&self, mapping: &Mapping, x: usize, y: usize) -> ([u16; 4], u8) {
        self.sample_uv(
            mapping.u.at(x, y).units(),
            mapping.v.at(x, y).units(),
            mapping
                .mask
                .map(|(u, v)| (u.at(x, y).units(), v.at(x, y).units())),
        )
    }

    pub(crate) fn visit_span(
        &self,
        mapping: &Mapping,
        y: usize,
        x_start: usize,
        alphas: &[u8],
        clips: Option<&[u8]>,
        mut f: impl FnMut(usize, u8, u8, [u16; 4], u8),
    ) {
        let mut u = mapping.u.at(x_start, y);
        let mut v = mapping.v.at(x_start, y);
        let mut m = mapping
            .mask
            .map(|(mu, mv)| (mu.at(x_start, y), mv.at(x_start, y)));
        for (i, &a) in alphas.iter().enumerate() {
            let x = x_start + i;
            let c = clips.map_or(255, |c| c[i]);
            if a > 0 && c > 0 {
                let (ink, mask) = self.sample_uv(
                    u.units(),
                    v.units(),
                    m.map(|(mu, mv)| (mu.units(), mv.units())),
                );
                f(x, a, c, ink, mask);
            }
            u = mapping.u.next(u, x + 1, y);
            v = mapping.v.next(v, x + 1, y);
            if let (Some((mu, mv)), Some((au, av))) = (&mut m, mapping.mask) {
                *mu = au.next(*mu, x + 1, y);
                *mv = av.next(*mv, x + 1, y);
            }
        }
    }
}

fn has_spot(space: &ColorSpace) -> bool {
    match space {
        ColorSpace::Separation(_) | ColorSpace::DeviceN(_) => true,
        ColorSpace::Indexed(index) => has_spot(index.base()),
        _ => false,
    }
}

fn separation_sample(
    space: &ColorSpace,
    values: &[Fixed],
    profile: &ProofProfile,
) -> Result<[u16; 4]> {
    match space {
        ColorSpace::Device(Device::Gray) => Ok([0, 0, 0, 65535 - from_fixed(values[0])]),
        ColorSpace::Device(Device::Cmyk) => Ok([0, 1, 2, 3].map(|i| from_fixed(values[i]))),
        ColorSpace::Indexed(table) => {
            let index = values[0].round();
            if !(0..=i64::from(table.hival())).contains(&index) {
                return Err(Error::new(format!(
                    "index {index} out of range of an Indexed color space of hival {}",
                    table.hival()
                )));
            }
            separation_sample(table.base(), table.components_at(index as usize), profile)
        }
        _ => profile.xyz_to_cmyk(space.proof_xyz(values, profile)?),
    }
}

#[cfg(test)]
mod tests;
