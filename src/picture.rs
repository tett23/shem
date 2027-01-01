//! The images of `Do`: their dictionaries, their samples as 8-bit RGB
//! with the opacity of an `SMask`, and their drawing by bilinear
//! interpolation (docs/adr/0027), the colors weighted by the opacity of the
//! samples (docs/adr/0061).
//!
//! [`load`] reads an image XObject and decodes it to the end, so that the
//! check of a page finds every error of an image before anything is
//! drawn. [`Mapping`] maps the center of a device pixel back into the
//! image by the exact inverse of the CTM, truncated to 2^−16 sample, and
//! [`draw`] fills the parallelogram of the image with the interpolated
//! samples, within the clip. Every computation is in integers.

use crate::clip::{Clip, mul_alpha};
use crate::color::{ColorSpace, Device, Rendering};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, div_round};
use crate::function::interpolate;
use crate::jpeg;
use crate::pdf::filter::Filters;
use crate::pdf::{Dict, Document, Object, Stream};
use crate::raster::{Canvas, FillRule, Path, Scratch, composite, visit_rows};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The most samples (`Width × Height × components`) an image may have
/// (docs/adr/0027).
pub const MAX_SAMPLES: u64 = jpeg::MAX_SAMPLES;

/// A decoded image: 8-bit RGB, row by row from the top, and the opacity
/// of its `SMask` at the size of the mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// `width × height × 3` bytes.
    pub rgb: Vec<u8>,
    pub mask: Option<Mask>,
    /// The opacity of the mask at the center of each sample, `width ×
    /// height` bytes, when the mask has another size (docs/adr/0061).
    opacity: Option<Vec<u8>>,
    /// The `OC` entry of the image, whose visibility `Do` decides
    /// (docs/adr/0074).
    pub optional: Option<Object>,
    /// Whether the image is a stencil mask, whose mask is painted in the
    /// fill color and which has no samples of its own (docs/adr/0068).
    pub stencil: bool,
}

/// The opacity of an `SMask`: `width × height` bytes, row by row from
/// the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub alpha: Vec<u8>,
}

impl Picture {
    /// The picture of `width × height` RGB samples and their mask, with
    /// the opacity of each sample (docs/adr/0061).
    pub fn new(width: usize, height: usize, rgb: Vec<u8>, mask: Option<Mask>) -> Picture {
        let opacity = mask
            .as_ref()
            .filter(|m| (m.width, m.height) != (width, height))
            .map(|m| opacity_at_centers(m, width, height));
        Picture {
            width,
            height,
            rgb,
            mask,
            opacity,
            optional: None,
            stencil: false,
        }
    }

    /// The picture of a stencil mask (docs/adr/0068).
    pub fn stencil(mask: Mask) -> Picture {
        Picture {
            width: mask.width,
            height: mask.height,
            rgb: Vec::new(),
            mask: Some(mask),
            opacity: None,
            optional: None,
            stencil: true,
        }
    }

    /// The bytes of the samples, the mask and the opacity of the samples.
    pub fn bytes(&self) -> usize {
        self.rgb.len()
            + self.mask.as_ref().map_or(0, |m| m.alpha.len())
            + self.opacity.as_ref().map_or(0, Vec::len)
    }

    /// The opacity `α(i, j)` of each sample, row by row from the top:
    /// the mask itself when it has the size of the image, the table of
    /// docs/adr/0061 when it has another, and `None` without a mask (every
    /// sample opaque).
    pub(crate) fn opacities(&self) -> Option<&[u8]> {
        let mask = self.mask.as_ref()?;
        if (mask.width, mask.height) == (self.width, self.height) {
            Some(&mask.alpha)
        } else {
            self.opacity.as_deref()
        }
    }
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

/// The error of an image over [`MAX_SAMPLES`] samples.
fn too_large() -> Error {
    jpeg::too_large()
}

/// The color space of an image: a device space, an `Indexed` space as the
/// RGB of its entries (ISO 32000-1 8.6.6.3), or another space of
/// docs/adr/0065.
enum Space {
    Device(Device),
    Indexed { hival: u8, palette: Vec<[u8; 3]> },
    Other(ColorSpace),
}

impl Space {
    /// The number of components of a sample.
    fn components(&self) -> usize {
        match self {
            Space::Device(d) => d.components(),
            Space::Indexed { .. } => 1,
            Space::Other(space) => space.components(),
        }
    }

    /// The space of an image, whose `Indexed` table takes the rendering
    /// (docs/adr/0066).
    fn load(doc: &Document, obj: &Object, rendering: Rendering) -> Result<(Space, bool)> {
        let space = ColorSpace::load(doc, obj)?;
        let visible = space.visible();
        let space = match space {
            ColorSpace::Device(d) => Space::Device(d),
            ColorSpace::Indexed(i) => Space::Indexed {
                hival: i.hival(),
                palette: (0..=usize::from(i.hival()))
                    .map(|k| i.entry_with(k, rendering))
                    .collect::<Result<_>>()?,
            },
            other => Space::Other(other),
        };
        Ok((space, visible))
    }
}

/// A positive integer entry.
fn positive(doc: &Document, dict: &Dict, key: &str) -> Result<usize> {
    match doc.get(dict, key)? {
        Some(Object::Int(n)) if n > 0 => {
            usize::try_from(n).map_err(|_| Error::new(format!("{key} too large")))
        }
        Some(other) => Err(Error::new(format!(
            "{key} of an image is not a positive integer: {}",
            other.describe()
        ))),
        None => Err(Error::new(format!("an image without {key}"))),
    }
}

/// The `Decode` array of an image as the pairs `[Dmin Dmax]` of its
/// components, or `None` without one (docs/adr/0068).
fn decode_pairs(doc: &Document, dict: &Dict, n: usize) -> Result<Option<Vec<[Fixed; 2]>>> {
    let Some(decode) = doc.get(dict, "Decode")? else {
        return Ok(None);
    };
    let values = match &decode {
        Object::Array(a) if a.len() == 2 * n => a
            .iter()
            .map(|v| doc.number(v))
            .collect::<Result<Vec<_>>>()?,
        _ => return Err(unsupported("Decode", &decode)),
    };
    Ok(Some(values.chunks(2).map(|p| [p[0], p[1]]).collect()))
}

/// What the `Decode` array does to the samples of a space
/// (docs/adr/0068): nothing (the default array), the affine map of each
/// 8-bit component of a device space, the map of an index, or the ranges
/// that the 8-bit components of another space map to.
enum Decoding {
    Identity,
    Device(Vec<[Fixed; 2]>),
    Index { pair: [Fixed; 2], max: i128 },
    Ranges(Vec<[Fixed; 2]>),
}

impl Decoding {
    fn new(pairs: Option<Vec<[Fixed; 2]>>, space: &Space, bits: u32) -> Decoding {
        let max = (1i64 << bits) - 1;
        match (pairs, space) {
            (None, Space::Other(other)) => Decoding::Ranges(other.ranges()),
            (None, _) => Decoding::Identity,
            (Some(pairs), Space::Device(_)) => {
                if pairs.iter().all(|&p| p == [Fixed::ZERO, Fixed::ONE]) {
                    Decoding::Identity
                } else {
                    Decoding::Device(pairs)
                }
            }
            (Some(pairs), Space::Indexed { hival, .. }) => {
                let top = |v: i64| Fixed::from_raw(v << 32);
                // `[0 hival]` keeps the indices as docs/adr/0027 did.
                if pairs[0] == [Fixed::ZERO, top(i64::from(*hival))]
                    || pairs[0] == [Fixed::ZERO, top(max)]
                {
                    Decoding::Identity
                } else {
                    Decoding::Index {
                        pair: pairs[0],
                        max: i128::from(max),
                    }
                }
            }
            (Some(pairs), Space::Other(_)) => Decoding::Ranges(pairs),
        }
    }

    /// The 8-bit component `c` of a device space after the map:
    /// `Dmin × 255 + c × (Dmax − Dmin)`, rounded to the nearest (ties to
    /// even) and kept within 0 to 255.
    fn device(&self, k: usize, c: u8) -> u8 {
        match self {
            Decoding::Device(pairs) => {
                let [lo, hi] = pairs[k];
                let n =
                    255 * i128::from(lo.raw()) + i128::from(c) * i128::from(hi.raw() - lo.raw());
                div_round(n, 1 << 32).clamp(0, 255) as u8
            }
            _ => c,
        }
    }

    /// The index of a sample `v`: `Dmin + v × (Dmax − Dmin) / (2^b − 1)`,
    /// rounded to the nearest (ties to even).
    fn index(&self, v: u32) -> i128 {
        match self {
            Decoding::Index {
                pair: [lo, hi],
                max,
            } => div_round(
                i128::from(lo.raw()) * max + i128::from(v) * i128::from(hi.raw() - lo.raw()),
                max << 32,
            ),
            _ => i128::from(v),
        }
    }

    /// The range `[lo hi]` that the 8-bit components map to, for `Matte`.
    fn range(&self, k: usize) -> [Fixed; 2] {
        match self {
            Decoding::Ranges(ranges) => ranges[k],
            _ => [Fixed::ZERO, Fixed::ONE],
        }
    }
}

/// The keys of the dictionary of an image, and the kinds of dictionaries
/// they are read in: an image, an `SMask`, or a stencil mask (an image
/// whose `ImageMask` is true, or the stream of a `Mask`) (docs/adr/0027,
/// docs/adr/0068). The entries of [`SKIPPED`] are read nowhere.
const IMAGE: u8 = 1;
const SMASK: u8 = 2;
const STENCIL: u8 = 4;
const KEYS: [(&[u8], u8); 18] = [
    (b"Type", IMAGE | SMASK | STENCIL),
    (b"Subtype", IMAGE | SMASK | STENCIL),
    (b"Width", IMAGE | SMASK | STENCIL),
    (b"Height", IMAGE | SMASK | STENCIL),
    (b"BitsPerComponent", IMAGE | SMASK | STENCIL),
    (b"ColorSpace", IMAGE | SMASK),
    (b"Filter", IMAGE | SMASK | STENCIL),
    (b"Decode", IMAGE | SMASK | STENCIL),
    (b"Length", IMAGE | SMASK | STENCIL),
    (b"DecodeParms", IMAGE | SMASK | STENCIL),
    (b"Interpolate", IMAGE | SMASK | STENCIL),
    (b"SMask", IMAGE),
    (b"Mask", IMAGE),
    (b"SMaskInData", IMAGE),
    (b"Intent", IMAGE | STENCIL),
    (b"OC", IMAGE | STENCIL),
    (b"ImageMask", STENCIL),
    (b"Matte", SMASK),
];

/// The entries of an image that are skipped (docs/adr/0068).
const SKIPPED: [&[u8]; 10] = [
    b"Alternates",
    b"Name",
    b"StructParent",
    b"ID",
    b"OPI",
    b"Metadata",
    b"OC",
    b"Measure",
    b"PtData",
    b"AF",
];

/// Checks the keys of an image, an SMask or a stencil mask: those of
/// [`KEYS`] for the kind and of [`SKIPPED`], `ImageMask` false in an
/// image, and no other.
fn check_keys(dict: &Dict, kind: u8) -> Result<()> {
    dict.iter().try_for_each(|(k, v)| {
        let k = k.as_slice();
        if KEYS
            .iter()
            .any(|(key, kinds)| *key == k && kinds & kind != 0)
            || SKIPPED.contains(&k)
        {
            return Ok(());
        }
        if kind == IMAGE && k == b"ImageMask" && *v == Object::Bool(false) {
            return Ok(());
        }
        Err(unsupported(&String::from_utf8_lossy(k), v))
    })
}

/// The samples of an image, after the filter.
pub(super) enum Samples {
    /// Packed rows of `bits` bits per component, a row's end on a byte.
    Packed { data: Vec<u8>, bits: u32 },
    /// 8-bit samples after the colour transform of the JPEG.
    Jpeg(Vec<u8>),
}

/// Reads the samples of `stream`, which has `width × height` pixels of
/// `components` components (docs/adr/0027).
fn samples(
    filters: &Filters,
    stream: &Stream,
    width: usize,
    height: usize,
    components: usize,
    bits: u32,
) -> Result<Samples> {
    let row = (width * components * bits as usize).div_ceil(8);
    let expected = row * height;
    let wrong_size = || Error::new("the image data does not have the size of the image");
    let bytes = filters
        .bytes(stream, expected, expected.max(1 << 26))
        .map_err(|error| {
            if error == crate::flate::too_large(expected) {
                wrong_size()
            } else {
                error
            }
        })?;
    if filters.is_jpeg() {
        let image = jpeg::decode(&bytes)?;
        let check = |key: &str, dict: usize, frame: usize| {
            if dict != frame {
                return Err(Error::new(format!(
                    "{key} {dict} of the image does not match the JPEG frame ({frame})"
                )));
            }
            Ok(())
        };
        check("Width", width, image.width as usize)?;
        check("Height", height, image.height as usize)?;
        check(
            "BitsPerComponent",
            bits as usize,
            usize::from(image.precision),
        )?;
        if components != usize::from(image.components) {
            return Err(Error::new(format!(
                "the color space of the image has {components} components but the JPEG frame {}",
                image.components
            )));
        }
        Ok(Samples::Jpeg(image.samples))
    } else {
        if bytes.len() != expected {
            return Err(wrong_size());
        }
        Ok(Samples::Packed {
            data: bytes.into_owned(),
            bits,
        })
    }
}

/// The component `i` of a packed row.
fn packed(row: &[u8], i: usize, bits: u32) -> u32 {
    match bits {
        8 => u32::from(row[i]),
        16 => u32::from(u16::from_be_bytes([row[2 * i], row[2 * i + 1]])),
        _ => {
            let bit = i * bits as usize;
            let shift = 8 - bits as usize - bit % 8;
            (u32::from(row[bit / 8]) >> shift) & ((1 << bits) - 1)
        }
    }
}

/// A sample of `bits` bits as 8 bits: `div_round(v × 255, 2^bits − 1)`,
/// never halfway since the divisor is odd.
fn eight_bits(v: u32, bits: u32) -> u8 {
    let max = (1u32 << bits) - 1;
    ((v * 255 + max / 2) / max) as u8
}

/// The dimensions and the number of samples of an image, within
/// [`MAX_SAMPLES`].
fn dimensions(doc: &Document, dict: &Dict, components: usize) -> Result<(usize, usize)> {
    let width = positive(doc, dict, "Width")?;
    let height = positive(doc, dict, "Height")?;
    let count = (width as u64)
        .checked_mul(height as u64)
        .and_then(|n| n.checked_mul(components as u64))
        .ok_or_else(too_large)?;
    if count > MAX_SAMPLES {
        return Err(too_large());
    }
    Ok((width, height))
}

fn bits_per_component(doc: &Document, dict: &Dict, allowed: &[i64]) -> Result<u32> {
    let bits = doc
        .get(dict, "BitsPerComponent")?
        .ok_or_else(|| Error::new("an image without BitsPerComponent"))?;
    match bits.as_int() {
        Some(b) if allowed.contains(&b) => Ok(b as u32),
        _ => Err(unsupported("BitsPerComponent", &bits)),
    }
}

/// The opacity of `mask` at the center of each sample of a `width ×
/// height` image: at `((2i + 1) MW / (2W), (2j + 1) MH / (2H))` truncated
/// to 2^−16 sample of the mask, interpolated as the mask is when it is
/// drawn (docs/adr/0061).
fn opacity_at_centers(mask: &Mask, width: usize, height: usize) -> Vec<u8> {
    let center = |k: usize, m: usize, n: usize| {
        (((2 * k as u128 + 1) * m as u128) << 16).div_euclid(2 * n as u128) as i128
    };
    (0..height)
        .flat_map(|j| (0..width).map(move |i| (i, j)))
        .map(|(i, j)| {
            sample_mask(
                mask,
                center(i, mask.width, width),
                center(j, mask.height, height),
            )
        })
        .collect()
}

/// The most colors of samples that the decoding of an image keeps
/// (docs/adr/0066).
const MAX_COLORS: usize = 1 << 16;

/// The colors of the samples of a space other than the device spaces,
/// computed once each up to [`MAX_COLORS`] of them (docs/adr/0066).
pub(crate) struct Colors<'s> {
    space: &'s ColorSpace,
    rendering: Rendering,
    ranges: Vec<[Fixed; 2]>,
    table: HashMap<[u8; crate::content::MAX_COMPONENTS], [u8; 3]>,
    /// Trial: the last color of each slot, by the packed components.
    slots: Vec<(u64, [u8; 3])>,
    shift: u32,
    /// Trial: the pixels looked up and the colors converted.
    gets: usize,
    converts: usize,
}

impl Drop for Colors<'_> {
    fn drop(&mut self) {
        if trial("SHEM_COUNT") == 1 {
            eprintln!(
                "colors: slots={} pixels={} converted={}",
                self.slots.len(),
                self.gets,
                self.converts
            );
        }
    }
}

/// Trial: a number of the environment, read once.
fn trial(name: &str) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

impl<'s> Colors<'s> {
    pub(crate) fn new(space: &'s ColorSpace, rendering: Rendering, pixels: usize) -> Colors<'s> {
        Colors::with_ranges(space, rendering, space.ranges(), pixels)
    }

    /// The colors of 8-bit components mapped to `ranges`, those of the
    /// `Decode` of an image (docs/adr/0068).
    pub(crate) fn with_ranges(
        space: &'s ColorSpace,
        rendering: Rendering,
        ranges: Vec<[Fixed; 2]>,
        pixels: usize,
    ) -> Colors<'s> {
        // Trial: with SHEM_FIT, at most a slot for each pixel, rounded up
        // to a power of two (at least 2).
        let bits = match trial("SHEM_BITS") as u32 {
            bits if trial("SHEM_FIT") == 1 => {
                bits.min(pixels.next_power_of_two().trailing_zeros().max(1))
            }
            bits => bits,
        };
        Colors {
            space,
            rendering,
            ranges,
            table: HashMap::new(),
            slots: match bits {
                0 => Vec::new(),
                bits => vec![(0, [0; 3]); 1 << bits],
            },
            shift: 64 - bits,
            gets: 0,
            converts: 0,
        }
    }

    /// The color of 8-bit components, each mapped to its range.
    pub(crate) fn get(&mut self, comps: &[u8]) -> Result<[u8; 3]> {
        self.gets += 1;
        if !self.slots.is_empty() && comps.len() < 8 {
            let key = comps.iter().fold(1u64, |k, &c| k << 8 | u64::from(c));
            let slot = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> self.shift) as usize;
            if self.slots[slot].0 == key {
                return Ok(self.slots[slot].1);
            }
            self.converts += 1;
            let color = self.convert(comps)?;
            self.slots[slot] = (key, color);
            return Ok(color);
        }
        let mut key = [0u8; crate::content::MAX_COMPONENTS];
        key[..comps.len()].copy_from_slice(comps);
        if let Some(&color) = self.table.get(&key) {
            return Ok(color);
        }
        self.converts += 1;
        let color = self.convert(comps)?;
        if self.table.len() < MAX_COLORS {
            self.table.insert(key, color);
        }
        Ok(color)
    }

    fn convert(&self, comps: &[u8]) -> Result<[u8; 3]> {
        let last = Fixed::from_int(255)?;
        let mut values = [Fixed::ZERO; crate::content::MAX_COMPONENTS];
        for ((&c, &[lo, hi]), out) in comps.iter().zip(&self.ranges).zip(&mut values) {
            *out = interpolate(Fixed::from_int(i64::from(c))?, Fixed::ZERO, last, lo, hi)?;
        }
        self.space.rgb_with(&values[..comps.len()], self.rendering)
    }
}

/// The rendering of an image: that of the graphics state, with the
/// intent of the image's `Intent` if it has one (docs/adr/0066).
pub(crate) fn image_rendering(
    doc: &Document,
    dict: &Dict,
    rendering: Rendering,
) -> Result<Rendering> {
    Ok(
        match doc.get(dict, "Intent")?.as_ref().and_then(Object::as_name) {
            Some(name) => Rendering {
                intent: crate::content::RenderingIntent::from_name(name),
                ..rendering
            },
            None => rendering,
        },
    )
}

/// Reads and decodes an image XObject (docs/adr/0027) under the default
/// rendering.
pub fn load(doc: &Document, stream: &Stream) -> Result<Picture> {
    load_with(doc, stream, Rendering::DEFAULT)
}

/// Reads and decodes an image XObject under the rendering of the graphics
/// state (docs/adr/0027, docs/adr/0066): a stencil mask, or an image with
/// its `SMask`, its `Mask` or its `Matte` (docs/adr/0068).
pub fn load_with(doc: &Document, stream: &Stream, rendering: Rendering) -> Result<Picture> {
    let dict = &stream.dict;
    let rendering = image_rendering(doc, dict, rendering)?;
    if doc.get(dict, "ImageMask")? == Some(Object::Bool(true)) {
        let mask = stencil(doc, stream, |o| doc.resolve(o))?;
        return Ok(Picture {
            optional: dict.get(b"OC".as_slice()).cloned(),
            ..Picture::stencil(mask)
        });
    }
    if jpx::uses_jpx(doc, dict) {
        return jpx::load(doc, stream, rendering);
    }
    check_keys(dict, IMAGE)?;
    let space = doc
        .get(dict, "ColorSpace")?
        .ok_or_else(|| Error::new("an image without ColorSpace"))?;
    let (space, visible) = Space::load(doc, &space, rendering)?;
    let n = space.components();
    let (width, height) = dimensions(doc, dict, n)?;
    let filters = Filters::from_dict(dict, |o| doc.resolve(o), true)?;
    let dct = filters.is_jpeg();
    let allowed: &[i64] = if dct {
        &[2, 4, 8, 12, 16]
    } else {
        &[1, 2, 4, 8, 16]
    };
    let bits = bits_per_component(doc, dict, allowed)?;
    let samples = samples(&filters, stream, width, height, n, bits)?;
    // The bits of a raw sample: those of the dictionary, or 8 for the
    // samples of a JPEG after its colour transform.
    let raw_bits = match &samples {
        Samples::Packed { bits, .. } => *bits,
        Samples::Jpeg(_) => 8,
    };
    let decoding = Decoding::new(decode_pairs(doc, dict, n)?, &space, raw_bits);
    let row_bytes = (width * n * raw_bits as usize).div_ceil(8);
    // The SMask wins over a Mask (ISO 32000-2 8.9.6.1).
    let (soft, matte) = match soft_mask(doc, dict)? {
        Some((mask, matte)) => (Some(mask), matte),
        None => (None, None),
    };
    let mask = match soft {
        Some(mask) => Some(mask),
        None => match image_mask(doc, dict, n)? {
            Some(MaskEntry::Stencil(mask)) => Some(mask),
            Some(MaskEntry::Key(ranges)) => Some(key_mask_samples(
                &ranges, width, height, n, &samples, row_bytes,
            )),
            None => None,
        },
    };
    // The opacity of each sample, for the colors of `Matte`.
    let matte = match (matte, &mask) {
        (Some(matte), Some(mask)) => {
            if matte.len() != n {
                return Err(Error::new(format!(
                    "Matte of {} components for an image of {n}",
                    matte.len()
                )));
            }
            if matches!(space, Space::Indexed { .. }) {
                return Err(Error::new("unsupported Matte of an Indexed image"));
            }
            let alpha = if (mask.width, mask.height) == (width, height) {
                mask.alpha.clone()
            } else {
                opacity_at_centers(mask, width, height)
            };
            Some((matte, alpha))
        }
        _ => None,
    };
    let mut rgb = vec![0u8; width * height * 3];
    let ranges: Vec<[Fixed; 2]> = (0..n).map(|k| decoding.range(k)).collect();
    let eight_bit_bytes: Option<&[u8]> = match &samples {
        Samples::Jpeg(data) => Some(data.as_slice()),
        Samples::Packed { data, bits: 8 } => Some(data.as_slice()),
        Samples::Packed { .. } => None,
    };
    if matte.is_none()
        && let Some(bytes) = eight_bit_bytes
        && (matches!(decoding, Decoding::Identity) || matches!(space, Space::Other(_)))
    {
        match &space {
            Space::Device(Device::Rgb) => rgb.copy_from_slice(bytes),
            Space::Device(Device::Gray) => {
                for (&g, out) in bytes.iter().zip(rgb.as_chunks_mut::<3>().0) {
                    out[0] = g;
                    out[1] = g;
                    out[2] = g;
                }
            }
            Space::Device(Device::Cmyk) => {
                for (cmyk, out) in bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(rgb.as_chunks_mut::<3>().0)
                {
                    out.copy_from_slice(&Device::Cmyk.rgb8(cmyk));
                }
            }
            Space::Indexed { hival, palette } => {
                let hival = *hival;
                for (&index, out) in bytes.iter().zip(rgb.as_chunks_mut::<3>().0) {
                    if index > hival {
                        return Err(Error::new(format!(
                            "index {index} out of range of an Indexed color space of hival {hival}"
                        )));
                    }
                    out.copy_from_slice(&palette[usize::from(index)]);
                }
            }
            Space::Other(other) => {
                let convert = |bytes: &[u8], rgb: &mut [u8]| -> Result<()> {
                    let mut colors =
                        Colors::with_ranges(other, rendering, ranges.clone(), rgb.len() / 3);
                    for (comp, out) in bytes.chunks_exact(n).zip(rgb.as_chunks_mut::<3>().0) {
                        out.copy_from_slice(&colors.get(comp)?);
                    }
                    Ok(())
                };
                let threads = trial("SHEM_THREADS");
                if threads > 1 && width * height >= 1 << 18 {
                    let pixels = (width * height).div_ceil(threads);
                    std::thread::scope(|scope| {
                        let tasks: Vec<_> = bytes
                            .chunks(pixels * n)
                            .zip(rgb.chunks_mut(pixels * 3))
                            .map(|(b, o)| scope.spawn(|| convert(b, o)))
                            .collect();
                        // the error of the first pixel that has one
                        tasks
                            .into_iter()
                            .try_for_each(|t| t.join().expect("a color task"))
                    })?;
                } else {
                    convert(bytes, &mut rgb)?;
                }
            }
        }
    } else {
        let mut comps = [0u8; crate::content::MAX_COMPONENTS];
        let mut colors = match &space {
            Space::Other(other) => Some(Colors::with_ranges(
                other,
                rendering,
                ranges,
                width * height,
            )),
            _ => None,
        };
        let mut convert_pixel = |out: &mut [u8],
                                 alpha_val: Option<u8>,
                                 raw_at: &dyn Fn(usize) -> u32,
                                 byte_at: &dyn Fn(usize) -> u8|
         -> Result<()> {
            let color = match &space {
                Space::Indexed { hival, palette } => {
                    let index = decoding.index(raw_at(0));
                    if !(0..=i128::from(*hival)).contains(&index) {
                        return Err(Error::new(format!(
                            "index {index} out of range of an Indexed color space of hival {hival}"
                        )));
                    }
                    palette[index as usize]
                }
                _ => {
                    for (k, c) in comps.iter_mut().enumerate().take(n) {
                        *c = decoding.device(k, byte_at(k));
                    }
                    if let (Some((matte_vals, _)), Some(a)) = (&matte, alpha_val) {
                        for k in 0..n {
                            comps[k] = unmatte(comps[k], a, matte_vals[k], decoding.range(k));
                        }
                    }
                    match &space {
                        Space::Device(d) => d.rgb8(&comps[..n]),
                        _ => colors
                            .as_mut()
                            .expect("the colors of another space")
                            .get(&comps[..n])?,
                    }
                }
            };
            out.copy_from_slice(&color);
            Ok(())
        };
        match &samples {
            Samples::Jpeg(data) => {
                let row_len = width * n;
                for y in 0..height {
                    let row = &data[y * row_len..(y + 1) * row_len];
                    let out_row = &mut rgb[y * width * 3..(y + 1) * width * 3];
                    let alpha_row = matte.as_ref().map(|(_, a)| &a[y * width..(y + 1) * width]);
                    for x in 0..width {
                        let px = &row[x * n..(x + 1) * n];
                        let a = alpha_row.map(|r| r[x]);
                        convert_pixel(
                            &mut out_row[x * 3..(x + 1) * 3],
                            a,
                            &|k| u32::from(px[k]),
                            &|k| px[k],
                        )?;
                    }
                }
            }
            Samples::Packed { data, bits } => {
                let bits = *bits;
                for y in 0..height {
                    let row = &data[y * row_bytes..];
                    let out_row = &mut rgb[y * width * 3..(y + 1) * width * 3];
                    let alpha_row = matte.as_ref().map(|(_, a)| &a[y * width..(y + 1) * width]);
                    for x in 0..width {
                        let base = x * n;
                        let a = alpha_row.map(|r| r[x]);
                        convert_pixel(
                            &mut out_row[x * 3..(x + 1) * 3],
                            a,
                            &|k| packed(row, base + k, bits),
                            &|k| eight_bits(packed(row, base + k, bits), bits),
                        )?;
                    }
                }
            }
        }
    }
    // A space whose colorants are all None paints nothing (docs/adr/0065).
    let mask = if visible {
        mask
    } else {
        Some(Mask {
            width,
            height,
            alpha: vec![0; width * height],
        })
    };
    Ok(Picture {
        optional: dict.get(b"OC".as_slice()).cloned(),
        ..Picture::new(width, height, rgb, mask)
    })
}

/// The color of a component `c` (8 bits of the range `[lo hi]`) of a
/// sample whose color was premultiplied over the `Matte` component `m`
/// with the opacity `alpha`: `m + (c − m) / α`, rounded to the nearest
/// (ties to even) within 0 to 255, and `m` where α is 0 (ISO 32000-2
/// 11.6.5.3, docs/adr/0068).
fn unmatte(c: u8, alpha: u8, m: Fixed, [lo, hi]: [Fixed; 2]) -> u8 {
    let d = i128::from(hi.raw()) - i128::from(lo.raw());
    if d == 0 {
        return c;
    }
    // m as 8 bits of the range: M / d.
    let m = 255 * (i128::from(m.raw()) - i128::from(lo.raw()));
    let a = i128::from(alpha);
    let (num, den) = if a == 0 {
        (m, d)
    } else {
        (m * a + (i128::from(c) * d - m) * 255, d * a)
    };
    div_round(num, den).clamp(0, 255) as u8
}

/// The `Mask` of an image: a stencil mask, or the ranges of a color key
/// (docs/adr/0068).
enum MaskEntry {
    Stencil(Mask),
    Key(Vec<[i64; 2]>),
}

/// Reads the `Mask` of an image of `n` components, if it has one.
fn image_mask(doc: &Document, dict: &Dict, n: usize) -> Result<Option<MaskEntry>> {
    let Some(obj) = dict.get(b"Mask".as_slice()) else {
        return Ok(None);
    };
    let num = match obj {
        Object::Ref(r) => Some(r.num),
        _ => None,
    };
    match doc.resolve(obj)? {
        Object::Stream(s) => stencil(doc, &s, |o| doc.resolve(o))
            .map(|m| Some(MaskEntry::Stencil(m)))
            .map_err(|e| num.map_or(e.clone(), |n| e.at_object(n))),
        Object::Array(a) if a.len() == 2 * n => {
            let values = a
                .iter()
                .map(|v| {
                    doc.resolve(v)?
                        .as_int()
                        .ok_or_else(|| unsupported("Mask", v))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Some(MaskEntry::Key(
                values.chunks(2).map(|p| [p[0], p[1]]).collect(),
            )))
        }
        other => Err(unsupported("Mask", &other)),
    }
}

/// The opacity of a color key mask: 0 for the samples whose components
/// are all within their ranges, ends included, before `Decode`, and 255
/// for the others (docs/adr/0068).
#[allow(dead_code)]
pub(super) fn key_mask(
    ranges: &[[i64; 2]],
    width: usize,
    height: usize,
    n: usize,
    raw: impl Fn(usize, usize) -> u32,
) -> Mask {
    let alpha = (0..width * height)
        .map(|i| {
            let keyed = (0..n).all(|k| {
                let [lo, hi] = ranges[k];
                (lo..=hi).contains(&i64::from(raw(i, k)))
            });
            if keyed { 0 } else { 255 }
        })
        .collect();
    Mask {
        width,
        height,
        alpha,
    }
}

pub(super) fn key_mask_samples(
    ranges: &[[i64; 2]],
    width: usize,
    height: usize,
    n: usize,
    samples: &Samples,
    row_bytes: usize,
) -> Mask {
    let mut alpha = Vec::with_capacity(width * height);
    match samples {
        Samples::Jpeg(data) => {
            let row_len = width * n;
            for y in 0..height {
                let row = &data[y * row_len..];
                for x in 0..width {
                    let px = &row[x * n..];
                    let keyed = (0..n).all(|k| {
                        let [lo, hi] = ranges[k];
                        (lo..=hi).contains(&i64::from(px[k]))
                    });
                    alpha.push(if keyed { 0 } else { 255 });
                }
            }
        }
        Samples::Packed { data, bits: 8 } => {
            for y in 0..height {
                let row = &data[y * row_bytes..];
                for x in 0..width {
                    let px = &row[x * n..];
                    let keyed = (0..n).all(|k| {
                        let [lo, hi] = ranges[k];
                        (lo..=hi).contains(&i64::from(px[k]))
                    });
                    alpha.push(if keyed { 0 } else { 255 });
                }
            }
        }
        Samples::Packed { data, bits } => {
            let bits = *bits;
            for y in 0..height {
                let row = &data[y * row_bytes..];
                for x in 0..width {
                    let base = x * n;
                    let keyed = (0..n).all(|k| {
                        let [lo, hi] = ranges[k];
                        (lo..=hi).contains(&i64::from(packed(row, base + k, bits)))
                    });
                    alpha.push(if keyed { 0 } else { 255 });
                }
            }
        }
    }
    Mask {
        width,
        height,
        alpha,
    }
}

/// The `SMask` of an image, if it has one, with its `Matte`.
fn soft_mask(doc: &Document, dict: &Dict) -> Result<Option<(Mask, Option<Vec<Fixed>>)>> {
    let Some(obj) = dict.get(b"SMask".as_slice()) else {
        return Ok(None);
    };
    let num = match obj {
        Object::Ref(r) => Some(r.num),
        _ => None,
    };
    let mask = match doc.resolve(obj)? {
        Object::Stream(s) => load_mask(doc, &s),
        other => Err(unsupported("SMask", &other)),
    };
    Ok(Some(
        mask.map_err(|e| num.map_or(e.clone(), |n| e.at_object(n)))?,
    ))
}

/// Reads a DeviceGray `SMask` of 1, 2, 4, 8 or 16 bits using the byte
/// filters, with its `Decode` and its `Matte`. The mask may have its own
/// size (docs/adr/0027, docs/adr/0068).
fn load_mask(doc: &Document, stream: &Stream) -> Result<(Mask, Option<Vec<Fixed>>)> {
    load_mask_with(doc, stream, |v| doc.resolve(v))
}

fn load_mask_with(
    doc: &Document,
    stream: &Stream,
    resolve_filter: impl FnMut(&Object) -> Result<Object>,
) -> Result<(Mask, Option<Vec<Fixed>>)> {
    let dict = &stream.dict;
    check_keys(dict, SMASK)?;
    if let Some(sub) = doc.get(dict, "Subtype")?
        && sub.as_name() != Some(b"Image")
    {
        return Err(unsupported("Subtype", &sub));
    }
    let space = doc
        .get(dict, "ColorSpace")?
        .ok_or_else(|| Error::new("an SMask without ColorSpace"))?;
    if space.as_name() != Some(b"DeviceGray") {
        return Err(Error::new(format!(
            "unsupported ColorSpace {} of an SMask",
            space.describe()
        )));
    }
    let (width, height) = dimensions(doc, dict, 1)?;
    let bits = bits_per_component(doc, dict, &[1, 2, 4, 8, 16])?;
    let decoding = Decoding::new(
        decode_pairs(doc, dict, 1)?,
        &Space::Device(Device::Gray),
        bits,
    );
    let matte = match doc.get(dict, "Matte")? {
        None => None,
        Some(Object::Array(a)) => Some(
            a.iter()
                .map(|v| doc.number(v))
                .collect::<Result<Vec<_>>>()?,
        ),
        Some(other) => return Err(unsupported("Matte", &other)),
    };
    let filters = Filters::from_dict(dict, resolve_filter, true)?;
    if filters.is_jpeg() {
        return Err(Error::new("unsupported Filter DCTDecode of an SMask"));
    }
    if filters.is_jpx() {
        return Err(Error::new("unsupported Filter JPXDecode of an SMask"));
    }
    let data = match samples(&filters, stream, width, height, 1, bits)? {
        Samples::Packed { data, .. } => data,
        Samples::Jpeg(_) => unreachable!("the filter is not DCTDecode"),
    };
    let row_bytes = (width * bits as usize).div_ceil(8);
    let alpha = if bits == 8 && matches!(decoding, Decoding::Identity) {
        data
    } else {
        let mut alpha = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = &data[y * row_bytes..];
            for x in 0..width {
                let v = packed(row, x, bits);
                alpha.push(decoding.device(0, eight_bits(v, bits)));
            }
        }
        alpha
    };
    Ok((
        Mask {
            width,
            height,
            alpha,
        },
        matte,
    ))
}

/// Reads a stencil mask, the image of a `Do` whose `ImageMask` is true or
/// the stream of a `Mask`: its 1-bit samples as the opacity 255 where it
/// paints (the samples 0, or 1 with `Decode [1 0]`) and 0 elsewhere
/// (docs/adr/0068).
pub(crate) fn stencil(
    doc: &Document,
    stream: &Stream,
    resolve_filter: impl FnMut(&Object) -> Result<Object>,
) -> Result<Mask> {
    let dict = &stream.dict;
    check_keys(dict, STENCIL)?;
    match doc.get(dict, "ImageMask")? {
        Some(Object::Bool(true)) => {}
        other => {
            return Err(Error::new(format!(
                "a Mask whose ImageMask is not true: {}",
                other.map_or("none".into(), |o| o.describe())
            )));
        }
    }
    let (width, height) = dimensions(doc, dict, 1)?;
    if let Some(bits) = doc.get(dict, "BitsPerComponent")?
        && bits != Object::Int(1)
    {
        return Err(unsupported("BitsPerComponent", &bits));
    }
    let paint_one = match decode_pairs(doc, dict, 1)?.as_deref() {
        None | Some([[Fixed::ZERO, Fixed::ONE]]) => false,
        Some([[Fixed::ONE, Fixed::ZERO]]) => true,
        Some(_) => {
            let decode = doc.get(dict, "Decode")?.unwrap_or(Object::Null);
            return Err(unsupported("Decode", &decode));
        }
    };
    let filters = Filters::from_dict(dict, resolve_filter, true)?;
    if filters.is_jpx() {
        return Err(Error::new("unsupported ImageMask with JPXDecode"));
    }
    if filters.is_jpeg() {
        return Err(Error::new("unsupported Filter DCTDecode of a stencil mask"));
    }
    let data = match samples(&filters, stream, width, height, 1, 1)? {
        Samples::Packed { data, .. } => data,
        Samples::Jpeg(_) => unreachable!("the filter is not DCTDecode"),
    };
    let row_bytes = width.div_ceil(8);
    let mut alpha = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = &data[y * row_bytes..];
        for x in 0..width {
            let v = (row[x / 8] >> (7 - (x % 8))) & 1;
            alpha.push(if (v == 1) == paint_one { 255 } else { 0 });
        }
    }
    Ok(Mask {
        width,
        height,
        alpha,
    })
}

/// The decoded images of a document, by their object numbers, shared by
/// the pages, the check and the rendering (docs/adr/0027). Whether an
/// image comes from the cache changes nothing of the output. The cache
/// holds at most [`PictureCache::BUDGET`] bytes of samples and tables of
/// opacity ([`Picture::bytes`], docs/adr/0061); an image beyond it is
/// decoded again when it is placed.
#[derive(Default)]
pub struct PictureCache {
    table: Mutex<BTreeMap<PictureKey, Arc<Picture>>>,
    bytes: Mutex<usize>,
}

/// The key of a decoded image: its object number and the rendering of the
/// graphics state where it is placed (docs/adr/0066).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PictureKey {
    pub num: u32,
    pub rendering: Rendering,
}

impl From<u32> for PictureKey {
    /// The key of an image under the default rendering.
    fn from(num: u32) -> PictureKey {
        PictureKey {
            num,
            rendering: Rendering::DEFAULT,
        }
    }
}

impl PictureCache {
    /// The most bytes of samples and tables of opacity the cache keeps.
    pub const BUDGET: usize = 1 << 28;

    pub fn new() -> PictureCache {
        PictureCache::default()
    }

    /// The decoded image of a key if it is in the cache.
    pub fn cached(&self, key: impl Into<PictureKey>) -> Option<Arc<Picture>> {
        self.table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key.into())
            .cloned()
    }

    /// The decoded image of a key, loaded by `load` if it is not in the
    /// cache.
    pub fn get(
        &self,
        key: impl Into<PictureKey>,
        load: impl FnOnce() -> Result<Picture>,
    ) -> Result<Arc<Picture>> {
        let num = key.into();
        if let Some(p) = self
            .table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&num)
        {
            return Ok(p.clone());
        }
        let picture = Arc::new(load()?);
        let size = picture.bytes();
        let mut bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
        if *bytes + size <= Self::BUDGET {
            let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
            if let std::collections::btree_map::Entry::Vacant(slot) = table.entry(num) {
                *bytes += size;
                slot.insert(picture.clone());
            }
        }
        Ok(picture)
    }
}

// ---------------------------------------------------------------------------
// The inverse mapping of pixels into the image.

/// A value of an axis in 2^−16 sample units, or one beyond the range of
/// i128 on one side, which is beyond every edge of the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Exact { q: i128, r: i128 },
    Far(bool),
}

impl Value {
    /// The value in 2^−16 units, a far one as ±2^120.
    fn units(self) -> i128 {
        match self {
            Value::Exact { q, .. } => q,
            Value::Far(negative) => {
                if negative {
                    -(1 << 120)
                } else {
                    1 << 120
                }
            }
        }
    }
}

/// Values beyond this are far: beyond every edge of an image, whatever
/// the direction, with room for the steps.
const FAR: i128 = 1 << 120;

/// `floor(n × m / d)` and the remainder `n × m − floor × d`, exactly, for
/// `d > 0` and `0 ≤ m < 2^43` (docs/adr/0027). The product `n × m` may
/// exceed i128: the quotient of `n` by `d` is multiplied first, and the
/// remainder times `m` is divided bit by bit.
fn mul_div(n: i128, m: i128, d: i128) -> Value {
    debug_assert!(d > 0 && (0..1 << 43).contains(&m));
    let (qn, rn) = (n.div_euclid(d), n.rem_euclid(d));
    // floor(rn × m / d) with rn < d < 2^127: the bits of m from the top.
    let (mut q, mut acc) = (0i128, 0i128);
    (0..43).rev().for_each(|bit| {
        acc *= 2;
        q *= 2;
        if m >> bit & 1 == 1 {
            acc += rn;
        }
        while acc >= d {
            acc -= d;
            q += 1;
        }
    });
    match qn.checked_mul(m).and_then(|v| v.checked_add(q)) {
        Some(v) if v.abs() < FAR => Value::Exact { q: v, r: acc },
        _ => Value::Far(qn < 0),
    }
}

/// One axis of the inverse mapping: `floor(m (sx·x + sy·y + k) / d)` in
/// 2^−16 sample units for the pixel `(x, y)`, with `d > 0`.
#[derive(Clone, Copy, Debug)]
struct Axis {
    m: i128,
    d: i128,
    k: i128,
    sx: i128,
    sy: i128,
    /// The step of a pixel in x: `floor(m sx / d)` and its remainder, when
    /// they fit.
    step: Option<(i128, i128)>,
}

impl Axis {
    fn new(m: i128, d: i128, k: i128, sx: i128, sy: i128) -> Axis {
        let step = match mul_div(sx, m, d) {
            Value::Exact { q, r } => Some((q, r)),
            Value::Far(_) => None,
        };
        Axis {
            m,
            d,
            k,
            sx,
            sy,
            step,
        }
    }

    /// The value at a pixel. The numerator fits in i128: the bounds of
    /// [`Mapping::new`] hold its terms below 2^120.
    fn at(&self, x: usize, y: usize) -> Value {
        let n = self.sx * x as i128 + self.sy * y as i128 + self.k;
        mul_div(n, self.m, self.d)
    }

    /// The value one pixel to the right of an exact value.
    fn next(&self, v: Value, x: usize, y: usize) -> Value {
        let (Value::Exact { q, r }, Some((qs, rs))) = (v, self.step) else {
            return self.at(x, y);
        };
        let (mut q, mut r) = (q + qs, r + rs);
        if r >= self.d {
            r -= self.d;
            q += 1;
        }
        if q.abs() < FAR {
            Value::Exact { q, r }
        } else {
            self.at(x, y)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DirectCopy {
    x_left: i64,
    y_top: i64,
    flip_x: bool,
    flip_y: bool,
}

/// The inverse of the CTM of an image, from the centers of the pixels to
/// 2^−16 sample units of the image and of its mask (docs/adr/0027).
pub struct Mapping {
    u: Axis,
    v: Axis,
    mask: Option<(Axis, Axis)>,
    axis_aligned: bool,
    direct: Option<DirectCopy>,
}

/// The raw values of a CTM whose corners map within the device
/// (`to_device` of the unit square): |e|, |f| ≤ 2^55 and |a|, |b|, |c|,
/// |d| ≤ 2^56, rounded.
const RAW_BOUND: i128 = 1 << 57;

impl Mapping {
    /// The mapping of the unit square under `ctm` (whose entries are
    /// Q32.32) to a `width` × `height` image with a mask of `mask`.
    /// `None` if the CTM is singular, when nothing is drawn. An error if
    /// the entries are beyond the bounds that the corners imply.
    pub fn new(
        ctm: &Matrix,
        width: usize,
        height: usize,
        mask: Option<(usize, usize)>,
    ) -> Result<Option<Mapping>> {
        let [a, b, c, d, e, f] =
            [ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f].map(|v| i128::from(v.raw()));
        if [a, b, c, d, e, f].iter().any(|v| v.abs() > RAW_BOUND) {
            return Err(Error::new("image outside the range of coordinates"));
        }
        let det = a * d - b * c;
        if det == 0 {
            return Ok(None);
        }
        let axis_aligned = b == 0 && c == 0;
        let frac_mask = (1i128 << 32) - 1;
        let direct = if axis_aligned
            && (e & frac_mask) == 0
            && (f & frac_mask) == 0
            && a.unsigned_abs() == (width as u128) << 32
            && d.unsigned_abs() == (height as u128) << 32
        {
            let e_px = (e >> 32) as i64;
            let f_px = (f >> 32) as i64;
            let flip_x = a < 0;
            let flip_y = d > 0;
            let x_left = if flip_x { e_px - width as i64 } else { e_px };
            let y_top = if flip_y { f_px } else { f_px - height as i64 };
            Some(DirectCopy {
                x_left,
                y_top,
                flip_x,
                flip_y,
            })
        } else {
            None
        };
        // The center of the pixel (0, 0) is (2^31, 2^31) in raw units, and
        // a pixel is 2^32.
        let half = 1i128 << 31;
        let one = 1i128 << 32;
        // s = (d (X − e) − c (Y − f)) / det, in samples u = W s
        let (mut ku, mut sxu, mut syu) = (d * (half - e) - c * (half - f), d * one, -c * one);
        // t = (−b (X − e) + a (Y − f)) / det, in samples v = H (1 − t)
        let (mut kv, mut sxv, mut syv) = (det + b * (half - e) - a * (half - f), b * one, -a * one);
        let mut d = det;
        if d < 0 {
            [
                &mut d, &mut ku, &mut sxu, &mut syu, &mut kv, &mut sxv, &mut syv,
            ]
            .iter_mut()
            .for_each(|v| **v = -**v);
        }
        let axes = |w: usize, h: usize| {
            (
                Axis::new((w as i128) << 16, d, ku, sxu, syu),
                Axis::new((h as i128) << 16, d, kv, sxv, syv),
            )
        };
        let (u, v) = axes(width, height);
        Ok(Some(Mapping {
            u,
            v,
            mask: mask.map(|(w, h)| axes(w, h)),
            axis_aligned,
            direct,
        }))
    }
}

/// The index of the sample before a coordinate and the weight of the
/// next one: `floor(c − 1/2)` and its fraction in 2^−16 units.
fn split(c: i128) -> (i128, i128) {
    let c = c - (1 << 15);
    (c.div_euclid(1 << 16), c.rem_euclid(1 << 16))
}

/// The bilinear interpolation of four samples at `(fx, fy)`, in 2^−16
/// units, rounded to the nearest, ties to even (docs/adr/0027).
fn bilinear(s00: u8, s10: u8, s01: u8, s11: u8, fx: i128, fy: i128) -> u8 {
    let (fx, fy) = (fx as u64, fy as u64);
    let weigh = |a: u8, b: u8| u64::from(a) * ((1 << 16) - fx) + u64::from(b) * fx;
    let sum = weigh(s00, s10) * ((1 << 16) - fy) + weigh(s01, s11) * fy;
    let (q, r) = (sum >> 32, sum & ((1 << 32) - 1));
    let up = r > 1 << 31 || (r == 1 << 31 && q & 1 == 1);
    (q + u64::from(up)) as u8
}

/// The four samples around `(u, v)`, clamped to the edges, and the
/// weights: `(i0, i1, j0, j1, fx, fy)`.
fn corners(
    u: i128,
    v: i128,
    width: usize,
    height: usize,
) -> (usize, usize, usize, usize, i128, i128) {
    let (i0, fx) = split(u);
    let (j0, fy) = split(v);
    let clamp = |i: i128, n: usize| i.clamp(0, n as i128 - 1) as usize;
    (
        clamp(i0, width),
        clamp(i0 + 1, width),
        clamp(j0, height),
        clamp(j0 + 1, height),
        fx,
        fy,
    )
}

/// The RGB of the image at precomputed sample indices `(i0, i1, j0, j1)`
/// and weights `(fx, fy)` in 2^−16 units, with the opacity `alpha` of each
/// sample ([`Picture::opacities`]) (docs/adr/0061).
#[inline]
#[allow(clippy::too_many_arguments)]
fn sample_at(
    picture: &Picture,
    alpha: Option<&[u8]>,
    i0: usize,
    i1: usize,
    j0: usize,
    j1: usize,
    fx: u64,
    fy: u64,
) -> [u8; 3] {
    let rgb = &picture.rgb;
    if fx == 0 && fy == 0 {
        let idx = (j0 * picture.width + i0) * 3;
        return [rgb[idx], rgb[idx + 1], rgb[idx + 2]];
    }
    let row0 = j0 * picture.width;
    let row1 = j1 * picture.width;
    let s00 = row0 + i0;
    let s10 = row0 + i1;
    let s01 = row1 + i0;
    let s11 = row1 + i1;
    let (gx, gy) = ((1 << 16) - fx, (1 << 16) - fy);
    if let Some(a) = alpha {
        let a0 = u64::from(a[s00]);
        let a1 = u64::from(a[s10]);
        let a2 = u64::from(a[s01]);
        let a3 = u64::from(a[s11]);
        if [a0, a1, a2, a3] != [255; 4] {
            let w0 = gx * gy * a0;
            let w1 = fx * gy * a1;
            let w2 = gx * fy * a2;
            let w3 = fx * fy * a3;
            let d = w0 + w1 + w2 + w3;
            if d > 0 {
                let p00 = s00 * 3;
                let p10 = s10 * 3;
                let p01 = s01 * 3;
                let p11 = s11 * 3;
                return std::array::from_fn(|k| {
                    let n = w0 * u64::from(rgb[p00 + k])
                        + w1 * u64::from(rgb[p10 + k])
                        + w2 * u64::from(rgb[p01 + k])
                        + w3 * u64::from(rgb[p11 + k]);
                    let (q, r) = (n / d, n % d);
                    let up = 2 * r > d || (2 * r == d && q & 1 == 1);
                    (q + u64::from(up)) as u8
                });
            }
        }
    }
    let p00 = s00 * 3;
    let p10 = s10 * 3;
    let p01 = s01 * 3;
    let p11 = s11 * 3;
    std::array::from_fn(|k| {
        let top = u64::from(rgb[p00 + k]) * gx + u64::from(rgb[p10 + k]) * fx;
        let bot = u64::from(rgb[p01 + k]) * gx + u64::from(rgb[p11 + k]) * fx;
        let sum = top * gy + bot * fy;
        let (q, r) = (sum >> 32, sum & ((1 << 32) - 1));
        let up = r > 1 << 31 || (r == 1 << 31 && q & 1 == 1);
        (q + u64::from(up)) as u8
    })
}

/// The RGB of the image at `(u, v)` in 2^−16 sample units, before it is
/// composited, with the opacity `alpha` of each sample
/// ([`Picture::opacities`]) (docs/adr/0061).
pub(crate) fn sample(picture: &Picture, alpha: Option<&[u8]>, u: i128, v: i128) -> [u8; 3] {
    let (i0, i1, j0, j1, fx, fy) = corners(u, v, picture.width, picture.height);
    sample_at(picture, alpha, i0, i1, j0, j1, fx as u64, fy as u64)
}

/// Multiplies the coverages `values` of the pixels `x0..` of row `y` by
/// the opacity of the stencil mask of `picture` at their centers,
/// interpolated as an `SMask` is (docs/adr/0068).
pub fn stencil_row(mapping: &Mapping, picture: &Picture, y: usize, x0: usize, values: &mut [u8]) {
    let Some(mask) = picture.mask.as_ref() else {
        return;
    };
    let mut u = mapping.u.at(x0, y);
    let mut v = mapping.v.at(x0, y);
    values.iter_mut().enumerate().for_each(|(i, value)| {
        let x = x0 + i;
        if *value > 0 {
            *value = mul_alpha(*value, sample_mask(mask, u.units(), v.units()));
        }
        u = mapping.u.next(u, x + 1, y);
        v = mapping.v.next(v, x + 1, y);
    });
}

/// The opacity of the mask at precomputed indices and weights.
#[inline]
fn sample_mask_at(mask: &Mask, i0: usize, i1: usize, j0: usize, j1: usize, fx: u64, fy: u64) -> u8 {
    let row0 = j0 * mask.width;
    let row1 = j1 * mask.width;
    if fx == 0 && fy == 0 {
        return mask.alpha[row0 + i0];
    }
    bilinear(
        mask.alpha[row0 + i0],
        mask.alpha[row0 + i1],
        mask.alpha[row1 + i0],
        mask.alpha[row1 + i1],
        fx as i128,
        fy as i128,
    )
}

/// The opacity of the mask at `(u, v)` in 2^−16 units of the mask.
fn sample_mask(mask: &Mask, u: i128, v: i128) -> u8 {
    let (i0, i1, j0, j1, fx, fy) = corners(u, v, mask.width, mask.height);
    sample_mask_at(mask, i0, i1, j0, j1, fx as u64, fy as u64)
}

#[inline]
fn clamp_axis_coord(c: i128, len: usize) -> (usize, usize, u64) {
    let (i0, f) = split(c);
    let max_i = len as i128 - 1;
    (
        i0.clamp(0, max_i) as usize,
        (i0 + 1).clamp(0, max_i) as usize,
        f as u64,
    )
}

fn fill_axis_table(
    axis: &Axis,
    len: usize,
    x_start: usize,
    x_end: usize,
    out: &mut Vec<(usize, usize, u64)>,
) {
    out.clear();
    if x_start >= x_end {
        return;
    }
    out.reserve(x_end - x_start);
    let mut u = axis.at(x_start, 0);
    for x in x_start..x_end {
        out.push(clamp_axis_coord(u.units(), len));
        u = axis.next(u, x + 1, 0);
    }
}

fn axis_x_bounds(path: &Path, width: usize, clip: Option<&Clip>) -> (usize, usize) {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    for &(px, _) in path.points() {
        min_x = min_x.min(px);
        max_x = max_x.max(px);
    }
    if min_x > max_x {
        return (0, 0);
    }
    let mut x0 = (min_x.div_euclid(256) - 1).max(0) as usize;
    let mut x1 = ((max_x + 255).div_euclid(256) + 1).clamp(0, width as i32) as usize;
    if let Some((bx0, _, bx1, _)) = clip.and_then(Clip::bounds) {
        x0 = x0.max(bx0);
        x1 = x1.min(bx1);
    }
    if x0 >= x1 { (0, 0) } else { (x0, x1) }
}

fn draw_direct(canvas: &mut Canvas, direct: DirectCopy, picture: &Picture, clip: Option<&Clip>) {
    let (width, height) = (canvas.width, canvas.height);
    let mut x0 = direct.x_left.max(0);
    let mut x1 = (direct.x_left + picture.width as i64).min(width as i64);
    let mut y0 = direct.y_top.max(0);
    let mut y1 = (direct.y_top + picture.height as i64).min(height as i64);
    if let Some(c) = clip {
        let Some((bx0, by0, bx1, by1)) = c.bounds() else {
            return;
        };
        x0 = x0.max(bx0 as i64);
        x1 = x1.min(bx1 as i64);
        y0 = y0.max(by0 as i64);
        y1 = y1.min(by1 as i64);
    }
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (x0_u, x1_u) = (x0 as usize, x1 as usize);
    for y in y0..y1 {
        let dy = (y - direct.y_top) as usize;
        let img_y = if direct.flip_y {
            picture.height - 1 - dy
        } else {
            dy
        };
        let src_row = &picture.rgb[img_y * picture.width * 3..(img_y + 1) * picture.width * 3];
        let dst_row = &mut canvas.pixels[(y as usize * width * 3)..][..width * 3];
        match clip {
            None => {
                if !direct.flip_x {
                    let sx0 = (x0 - direct.x_left) as usize;
                    let sx1 = (x1 - direct.x_left) as usize;
                    dst_row[x0_u * 3..x1_u * 3].copy_from_slice(&src_row[sx0 * 3..sx1 * 3]);
                } else {
                    for x in x0..x1 {
                        let img_x = picture.width - 1 - (x - direct.x_left) as usize;
                        dst_row[x as usize * 3..][..3].copy_from_slice(&src_row[img_x * 3..][..3]);
                    }
                }
            }
            Some(c) => {
                let Some((range, clips)) = c.span(y as usize, x0_u, x1_u) else {
                    continue;
                };
                if !direct.flip_x {
                    let mut i = 0;
                    while i < clips.len() {
                        let ca = clips[i];
                        if ca == 255 {
                            let start = i;
                            while i < clips.len() && clips[i] == 255 {
                                i += 1;
                            }
                            let xs = range.start + start;
                            let xe = range.start + i;
                            let sxs = (xs as i64 - direct.x_left) as usize;
                            let sxe = (xe as i64 - direct.x_left) as usize;
                            dst_row[xs * 3..xe * 3].copy_from_slice(&src_row[sxs * 3..sxe * 3]);
                        } else {
                            if ca > 0 {
                                let x = range.start + i;
                                let img_x = (x as i64 - direct.x_left) as usize;
                                let p = &mut dst_row[x * 3..][..3];
                                let s = &src_row[img_x * 3..][..3];
                                (0..3).for_each(|k| p[k] = composite(s[k], ca, p[k]));
                            }
                            i += 1;
                        }
                    }
                } else {
                    for (i, &ca) in clips.iter().enumerate() {
                        if ca == 0 {
                            continue;
                        }
                        let x = range.start + i;
                        let img_x = picture.width - 1 - (x as i64 - direct.x_left) as usize;
                        let p = &mut dst_row[x * 3..][..3];
                        let s = &src_row[img_x * 3..][..3];
                        if ca == 255 {
                            p.copy_from_slice(s);
                        } else {
                            (0..3).for_each(|k| p[k] = composite(s[k], ca, p[k]));
                        }
                    }
                }
            }
        }
    }
}

/// Draws `picture` within `path`, the parallelogram of its unit square,
/// on the canvas: each pixel the path covers gets the interpolated color
/// at the center of the pixel, with the opacity `coverage × mask × clip`,
/// composited as a fill is (docs/adr/0027).
pub fn draw(
    canvas: &mut Canvas,
    mut capture: Option<&mut crate::raster::Capture>,
    path: &Path,
    mapping: &Mapping,
    picture: &Picture,
    clip: Option<&Clip>,
    scratch: &mut Scratch,
) {
    if clip.is_some_and(Clip::is_empty) {
        return;
    }
    if picture.mask.is_none()
        && !picture.stencil
        && capture.is_none()
        && let Some(direct) = mapping.direct
    {
        draw_direct(canvas, direct, picture, clip);
        return;
    }
    let (width, height) = (canvas.width, canvas.height);
    let alpha = picture.opacities();
    if mapping.axis_aligned {
        let (x_start, x_end) = axis_x_bounds(path, width, clip);
        let mut u_table = std::mem::take(&mut scratch.u_table);
        let mut mu_table = std::mem::take(&mut scratch.mu_table);
        fill_axis_table(&mapping.u, picture.width, x_start, x_end, &mut u_table);
        if let (Some(mask), Some((mu_axis, _))) = (&picture.mask, mapping.mask) {
            fill_axis_table(&mu_axis, mask.width, x_start, x_end, &mut mu_table);
        }
        visit_rows(
            path,
            FillRule::NonZero,
            width,
            height,
            scratch,
            |y, x0, alphas| {
                let (range, clips) = match clip {
                    None => (x0..x0 + alphas.len(), None),
                    Some(c) => match c.span(y, x0, x0 + alphas.len()) {
                        Some((range, clips)) => (range, Some(clips)),
                        None => return,
                    },
                };
                let alphas = &alphas[range.start - x0..range.end - x0];
                let (j0, j1, fy) = clamp_axis_coord(mapping.v.at(0, y).units(), picture.height);
                let mv = mapping
                    .mask
                    .zip(picture.mask.as_ref())
                    .map(|((_, mv_axis), mask)| {
                        clamp_axis_coord(mv_axis.at(0, y).units(), mask.height)
                    });
                alphas.iter().enumerate().for_each(|(i, &a)| {
                    let x = range.start + i;
                    let mut opacity = a;
                    if let (Some(mask), Some((mj0, mj1, mfy))) = (&picture.mask, mv) {
                        let (mi0, mi1, mfx) = if x >= x_start && x < x_end {
                            mu_table[x - x_start]
                        } else {
                            let mu_axis = mapping.mask.expect("mask mapping").0;
                            clamp_axis_coord(mu_axis.at(x, y).units(), mask.width)
                        };
                        opacity =
                            mul_alpha(opacity, sample_mask_at(mask, mi0, mi1, mj0, mj1, mfx, mfy));
                    }
                    if let Some(clips) = clips {
                        opacity = mul_alpha(opacity, clips[i]);
                    }
                    if opacity > 0 {
                        let (i0, i1, fx) = if x >= x_start && x < x_end {
                            u_table[x - x_start]
                        } else {
                            clamp_axis_coord(mapping.u.at(x, y).units(), picture.width)
                        };
                        let rgb = sample_at(picture, alpha, i0, i1, j0, j1, fx, fy);
                        if let Some(capture) = capture.as_deref_mut() {
                            capture.paint_pixel(canvas, x, y, opacity, rgb);
                        } else {
                            let p = &mut canvas.pixels[(y * width + x) * 3..][..3];
                            if opacity == 255 {
                                p.copy_from_slice(&rgb);
                            } else {
                                (0..3).for_each(|k| p[k] = composite(rgb[k], opacity, p[k]));
                            }
                        }
                    }
                });
            },
        );
        scratch.u_table = u_table;
        scratch.mu_table = mu_table;
        return;
    }
    visit_rows(
        path,
        FillRule::NonZero,
        width,
        height,
        scratch,
        |y, x0, alphas| {
            // The run within the clip, and the clip values of its pixels.
            let (range, clips) = match clip {
                None => (x0..x0 + alphas.len(), None),
                Some(c) => match c.span(y, x0, x0 + alphas.len()) {
                    Some((range, clips)) => (range, Some(clips)),
                    None => return,
                },
            };
            let alphas = &alphas[range.start - x0..range.end - x0];
            let mut u = mapping.u.at(range.start, y);
            let mut v = mapping.v.at(range.start, y);
            let mut m = mapping
                .mask
                .map(|(mu, mv)| (mu.at(range.start, y), mv.at(range.start, y)));
            alphas.iter().enumerate().for_each(|(i, &a)| {
                let x = range.start + i;
                let mut opacity = a;
                if let (Some(mask), Some((mu, mv))) = (&picture.mask, m) {
                    opacity = mul_alpha(opacity, sample_mask(mask, mu.units(), mv.units()));
                }
                if let Some(clips) = clips {
                    opacity = mul_alpha(opacity, clips[i]);
                }
                if opacity > 0 {
                    let rgb = sample(picture, alpha, u.units(), v.units());
                    if let Some(capture) = capture.as_deref_mut() {
                        // The object is captured to be composited with
                        // transparency (docs/adr/0073).
                        capture.paint_pixel(canvas, x, y, opacity, rgb);
                    } else {
                        let p = &mut canvas.pixels[(y * width + x) * 3..][..3];
                        match opacity {
                            255 => p.copy_from_slice(&rgb),
                            a => (0..3).for_each(|k| p[k] = composite(rgb[k], a, p[k])),
                        }
                    }
                }
                u = mapping.u.next(u, x + 1, y);
                v = mapping.v.next(v, x + 1, y);
                if let (Some((mu, mv)), Some((au, av))) = (&mut m, mapping.mask) {
                    *mu = au.next(*mu, x + 1, y);
                    *mv = av.next(*mv, x + 1, y);
                }
            });
        },
    );
}

mod contone;
pub(crate) use contone::ContoneImage;
mod jpx;

#[cfg(test)]
mod tests;
