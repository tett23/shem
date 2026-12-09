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
use crate::error::{Error, Result, UnsupportedFeature};
use crate::fixed::{Fixed, Matrix};
use crate::function::interpolate;
use crate::jpeg;
use crate::pdf::filter::Filters;
use crate::pdf::{Dict, Document, Object, Stream, mark};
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

/// Whether the `Decode` array inverts the samples: `None` or the default
/// array `[0 1 …]` (`[0 hival]` for `Indexed`) is `false`, `[1 0 …]` is
/// `true`, and any other array is an error (docs/adr/0027).
fn inverted(doc: &Document, dict: &Dict, space: &Space) -> Result<bool> {
    let Some(decode) = doc.get(dict, "Decode")? else {
        return Ok(false);
    };
    let values = match &decode {
        Object::Array(a) => a
            .iter()
            .map(|v| doc.number(v))
            .collect::<Result<Vec<_>>>()?,
        _ => return Err(unsupported("Decode", &decode)),
    };
    let n = space.components();
    let top = match space {
        Space::Indexed { hival, .. } => crate::fixed::Fixed::from_int(i64::from(*hival))?,
        _ => crate::fixed::Fixed::ONE,
    };
    let pairs = || values.chunks(2);
    if values.len() != 2 * n {
        return Err(unsupported("Decode", &decode));
    }
    // Another space takes the ranges of its components (docs/adr/0065).
    if let Space::Other(other) = space {
        if pairs()
            .zip(other.ranges())
            .all(|(p, [lo, hi])| p[0] == lo && p[1] == hi)
        {
            return Ok(false);
        }
        return Err(unsupported("Decode", &decode));
    }
    if pairs().all(|p| p[0] == crate::fixed::Fixed::ZERO && p[1] == top) {
        return Ok(false);
    }
    if matches!(space, Space::Device(_))
        && pairs().all(|p| p[0] == crate::fixed::Fixed::ONE && p[1] == crate::fixed::Fixed::ZERO)
    {
        return Ok(true);
    }
    Err(unsupported("Decode", &decode))
}

/// The keys of the dictionary of an image, and the mask they are read in:
/// the image, its `SMask`, or both (docs/adr/0027).
const IMAGE: u8 = 1;
const SMASK: u8 = 2;
const KEYS: [(&[u8], u8); 13] = [
    (b"Type", IMAGE | SMASK),
    (b"Subtype", IMAGE | SMASK),
    (b"Width", IMAGE | SMASK),
    (b"Height", IMAGE | SMASK),
    (b"BitsPerComponent", IMAGE | SMASK),
    (b"ColorSpace", IMAGE | SMASK),
    (b"Filter", IMAGE | SMASK),
    (b"Decode", IMAGE | SMASK),
    (b"Length", IMAGE | SMASK),
    (b"DecodeParms", IMAGE | SMASK),
    (b"SMask", IMAGE),
    (b"Intent", IMAGE),
    (b"OC", IMAGE),
];

/// Checks the keys of an image or an SMask: `ImageMask` and
/// `Interpolate` may be false, and any other key not in [`KEYS`] is an
/// error (`Mask`, `Matte` and the rest).
fn check_keys(dict: &Dict, kind: u8) -> Result<()> {
    dict.iter().try_for_each(|(k, v)| {
        if KEYS
            .iter()
            .any(|(key, kinds)| *key == k.as_slice() && kinds & kind != 0)
        {
            return Ok(());
        }
        if kind == IMAGE && (k == b"ImageMask" || k == b"Interpolate") && *v == Object::Bool(false)
        {
            return Ok(());
        }
        Err(unsupported(&String::from_utf8_lossy(k), v))
    })
}

/// The samples of an image, after the filter.
enum Samples {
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
    table: HashMap<Vec<u8>, [u8; 3]>,
}

impl<'s> Colors<'s> {
    pub(crate) fn new(space: &'s ColorSpace, rendering: Rendering) -> Colors<'s> {
        Colors {
            space,
            rendering,
            ranges: space.ranges(),
            table: HashMap::new(),
        }
    }

    /// The color of 8-bit components, each mapped to its range.
    pub(crate) fn get(&mut self, comps: &[u8]) -> Result<[u8; 3]> {
        if let Some(&color) = self.table.get(comps) {
            return Ok(color);
        }
        let last = Fixed::from_int(255)?;
        let values = comps
            .iter()
            .zip(&self.ranges)
            .map(|(&c, &[lo, hi])| {
                interpolate(Fixed::from_int(i64::from(c))?, Fixed::ZERO, last, lo, hi)
            })
            .collect::<Result<Vec<_>>>()?;
        let color = self.space.rgb_with(&values, self.rendering)?;
        if self.table.len() < MAX_COLORS {
            self.table.insert(comps.to_vec(), color);
        }
        Ok(color)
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
/// state (docs/adr/0027, docs/adr/0066).
pub fn load_with(doc: &Document, stream: &Stream, rendering: Rendering) -> Result<Picture> {
    let dict = &stream.dict;
    let rendering = image_rendering(doc, dict, rendering)?;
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
    let allowed: &[i64] = match (&space, dct) {
        (_, true) => &[8, 12],
        (Space::Indexed { .. }, false) => &[1, 2, 4, 8],
        (_, false) => &[1, 2, 4, 8, 16],
    };
    let bits = bits_per_component(doc, dict, allowed)?;
    let invert = inverted(doc, dict, &space)?;
    let samples = samples(&filters, stream, width, height, n, bits)?;
    let mut rgb = vec![0u8; width * height * 3];
    let mut comps = [0u8; crate::content::MAX_COMPONENTS];
    // The colors of the samples of another space, computed once each.
    let mut colors = match &space {
        Space::Other(other) => Some(Colors::new(other, rendering)),
        _ => None,
    };
    let mut convert =
        |comps: &mut [u8; crate::content::MAX_COMPONENTS], out: &mut [u8]| -> Result<()> {
            let color = match &space {
                Space::Device(d) => {
                    if invert {
                        comps.iter_mut().for_each(|c| *c = 255 - *c);
                    }
                    d.rgb8(&comps[..n])
                }
                Space::Indexed { hival, palette } => {
                    let index = usize::from(comps[0]);
                    if index > usize::from(*hival) {
                        return Err(Error::new(format!(
                            "index {index} out of range of an Indexed color space of hival {hival}"
                        )));
                    }
                    palette[index]
                }
                Space::Other(_) => colors
                    .as_mut()
                    .expect("the colors of another space")
                    .get(&comps[..n])?,
            };
            out.copy_from_slice(&color);
            Ok(())
        };
    match &samples {
        Samples::Jpeg(data) => data
            .chunks_exact(n)
            .zip(rgb.as_chunks_mut::<3>().0.iter_mut())
            .try_for_each(|(pixel, out)| {
                comps[..n].copy_from_slice(pixel);
                convert(&mut comps, out)
            })?,
        Samples::Packed { data, bits } => {
            let row_bytes = (width * n * *bits as usize).div_ceil(8);
            let indexed = matches!(space, Space::Indexed { .. });
            data.chunks_exact(row_bytes)
                .zip(rgb.chunks_exact_mut(width * 3))
                .try_for_each(|(row, out)| {
                    out.as_chunks_mut::<3>()
                        .0
                        .iter_mut()
                        .enumerate()
                        .try_for_each(|(x, out)| {
                            (0..n).for_each(|k| {
                                let v = packed(row, x * n + k, *bits);
                                comps[k] = if indexed {
                                    v as u8
                                } else {
                                    eight_bits(v, *bits)
                                };
                            });
                            convert(&mut comps, out)
                        })
                })?;
        }
    }
    let mask = soft_mask(doc, dict)?;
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

/// The `SMask` of an image, if it has one.
fn soft_mask(doc: &Document, dict: &Dict) -> Result<Option<Mask>> {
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

/// Reads an 8-bit DeviceGray `SMask` using the byte filters.
/// The mask may have its own size (docs/adr/0027).
fn load_mask(doc: &Document, stream: &Stream) -> Result<Mask> {
    load_mask_with(doc, stream, |v| doc.resolve(v))
}

fn load_mask_with(
    doc: &Document,
    stream: &Stream,
    resolve_filter: impl FnMut(&Object) -> Result<Object>,
) -> Result<Mask> {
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
    let bits = bits_per_component(doc, dict, &[8])?;
    if inverted(doc, dict, &Space::Device(Device::Gray))? {
        return Err(Error::new("unsupported Decode [1 0] of an SMask"));
    }
    let filters = Filters::from_dict(dict, resolve_filter, true)?;
    if filters.is_jpeg() {
        return Err(Error::new("unsupported Filter DCTDecode of an SMask"));
    }
    if filters.is_jpx() {
        return Err(Error::new("unsupported Filter JPXDecode of an SMask"));
    }
    let alpha = match samples(&filters, stream, width, height, 1, bits)? {
        Samples::Packed { data, .. } => data,
        Samples::Jpeg(_) => unreachable!("the filter is not DCTDecode"),
    };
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

/// The inverse of the CTM of an image, from the centers of the pixels to
/// 2^−16 sample units of the image and of its mask (docs/adr/0027).
pub struct Mapping {
    u: Axis,
    v: Axis,
    mask: Option<(Axis, Axis)>,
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

/// The RGB of the image at `(u, v)` in 2^−16 sample units, before it is
/// composited, with the opacity `alpha` of each sample
/// ([`Picture::opacities`]) (docs/adr/0061).
pub(crate) fn sample(picture: &Picture, alpha: Option<&[u8]>, u: i128, v: i128) -> [u8; 3] {
    let (i0, i1, j0, j1, fx, fy) = corners(u, v, picture.width, picture.height);
    let samples = [(i0, j0), (i1, j0), (i0, j1), (i1, j1)].map(|(i, j)| j * picture.width + i);
    let rgb = &picture.rgb;
    let plain = || {
        std::array::from_fn(|k| {
            let [p00, p10, p01, p11] = samples.map(|n| rgb[n * 3 + k]);
            bilinear(p00, p10, p01, p11, fx, fy)
        })
    };
    let Some(alpha) = alpha.map(|a| samples.map(|n| u64::from(a[n]))) else {
        return plain();
    };
    if alpha == [255; 4] {
        return plain();
    }
    // The weights of docs/adr/0027 times the opacities: D < 2^40 and
    // N < 2^48.
    let (fx, fy) = (fx as u64, fy as u64);
    let (gx, gy) = ((1 << 16) - fx, (1 << 16) - fy);
    let weights = [gx * gy, fx * gy, gx * fy, fx * fy];
    let weighted: [u64; 4] = std::array::from_fn(|n| weights[n] * alpha[n]);
    let d: u64 = weighted.iter().sum();
    if d == 0 {
        return plain();
    }
    std::array::from_fn(|k| {
        let n: u64 = (0..4)
            .map(|m| weighted[m] * u64::from(rgb[samples[m] * 3 + k]))
            .sum();
        let (q, r) = (n / d, n % d);
        let up = 2 * r > d || (2 * r == d && q & 1 == 1);
        (q + u64::from(up)) as u8
    })
}

/// The opacity of the mask at `(u, v)` in 2^−16 units of the mask.
fn sample_mask(mask: &Mask, u: i128, v: i128) -> u8 {
    let (i0, i1, j0, j1, fx, fy) = corners(u, v, mask.width, mask.height);
    let at = |i: usize, j: usize| mask.alpha[j * mask.width + i];
    bilinear(at(i0, j0), at(i1, j0), at(i0, j1), at(i1, j1), fx, fy)
}

/// Draws `picture` within `path`, the parallelogram of its unit square,
/// on the canvas: each pixel the path covers gets the interpolated color
/// at the center of the pixel, with the opacity `coverage × mask × clip`,
/// composited as a fill is (docs/adr/0027).
pub fn draw(
    canvas: &mut Canvas,
    path: &Path,
    mapping: &Mapping,
    picture: &Picture,
    clip: Option<&Clip>,
    scratch: &mut Scratch,
) {
    if clip.is_some_and(Clip::is_empty) {
        return;
    }
    let (width, height) = (canvas.width, canvas.height);
    let pixels = &mut canvas.pixels;
    let alpha = picture.opacities();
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
                    let p = &mut pixels[(y * width + x) * 3..][..3];
                    match opacity {
                        255 => p.copy_from_slice(&rgb),
                        a => (0..3).for_each(|k| p[k] = composite(rgb[k], a, p[k])),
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

/// Checks image dictionary entries independently of the terminal codec.
pub(crate) fn image_fallback(
    doc: &Document,
    stream: &Stream,
    resources: &Dict,
) -> Result<Option<(UnsupportedFeature, usize, usize)>> {
    let Some(feature) = crate::pdf::filter::image_fallback(doc, stream)? else {
        return Ok(None);
    };
    let dict = &stream.dict;
    let stencil = image_boolean(doc, dict, "ImageMask")?;
    let space = match mark::get(doc, dict, "ColorSpace")? {
        None if stencil => None,
        Some(space) if !stencil => Some(mark::color(doc, resources, &space)?),
        _ => return Err(mark::invalid("image ColorSpace")),
    };
    let bits = match mark::get(doc, dict, "BitsPerComponent")? {
        None if stencil => Some(1),
        Some(object) => match object.as_int() {
            Some(1) => Some(1),
            _ => return Err(mark::invalid("image BitsPerComponent")),
        },
        _ => return Err(mark::invalid("image BitsPerComponent")),
    };
    if space.as_ref().is_some_and(|space| space.components != 1) {
        return Err(mark::invalid("monochrome image ColorSpace"));
    }
    if let (Some(space), Some(bits)) = (&space, bits)
        && space.indexed
        && bits > 8
    {
        return Err(mark::invalid("Indexed image BitsPerComponent"));
    }
    for (key, expected) in [("Type", b"XObject".as_slice()), ("Subtype", b"Image")] {
        if let Some(name) = mark::get(doc, dict, key)?
            && name.as_name() != Some(expected)
        {
            return Err(mark::invalid(key));
        }
    }
    if let Some(intent) = mark::get(doc, dict, "Intent")?
        && !matches!(
            intent.as_name(),
            Some(b"AbsoluteColorimetric" | b"RelativeColorimetric" | b"Saturation" | b"Perceptual")
        )
    {
        return Err(mark::invalid("Intent"));
    }
    image_boolean(doc, dict, "Interpolate")?;
    let components = if stencil {
        Some(1)
    } else {
        space.map(|space| space.components)
    };
    if let Some(decode) = mark::get(doc, dict, "Decode")? {
        let values = mark::numbers(doc, &decode, "Decode")?;
        if stencil {
            if !matches!(
                values.as_slice(),
                [Fixed::ZERO, Fixed::ONE] | [Fixed::ONE, Fixed::ZERO]
            ) {
                return Err(mark::invalid("image mask Decode"));
            }
        } else if components.is_some_and(|n| values.len() != n * 2) {
            return Err(mark::invalid("Decode"));
        }
    }
    if mark::get(doc, dict, "SMaskInData")?.is_some() {
        return Err(mark::invalid("SMaskInData"));
    }
    let (width, height) = dimensions(doc, dict, components.unwrap_or(1))?;
    if let Some(mask) = mark::get(doc, dict, "SMask")? {
        let Object::Stream(mask) = mask else {
            return Err(mark::invalid("SMask"));
        };
        if stencil {
            return Err(mark::invalid("SMask"));
        }
        mark::get(doc, &mask.dict, "Subtype")?;
        mark::get(doc, &mask.dict, "Decode")?;
        load_mask_with(doc, &mask, |v| mark::value(doc, v))?;
    }
    if let Some(mask) = mark::get(doc, dict, "Mask")? {
        if stencil {
            return Err(mark::invalid("Mask on an image mask"));
        }
        check_fallback_mask(doc, mask, components, bits)?;
    }
    for (key, object) in dict {
        if KEYS.iter().any(|(k, _)| *k == key)
            || matches!(
                key.as_slice(),
                b"ImageMask" | b"Interpolate" | b"Mask" | b"SMaskInData"
            )
        {
            continue;
        }
        let metadata = mark::value(doc, object)?;
        match (key.as_slice(), metadata) {
            (b"Metadata", Object::Stream(metadata)) => {
                mark::data(doc, &metadata)?;
            }
            (b"Name", Object::Name(_))
            | (b"ID", Object::String(_))
            | (b"StructParent", Object::Int(0..)) => {}
            _ => return Err(unsupported(&String::from_utf8_lossy(key), object)),
        }
    }
    Ok(Some((feature, width, height)))
}

fn image_boolean(doc: &Document, dict: &Dict, key: &str) -> Result<bool> {
    match mark::get(doc, dict, key)? {
        None | Some(Object::Bool(false)) => Ok(false),
        Some(Object::Bool(true)) => Ok(true),
        _ => Err(mark::invalid(key)),
    }
}

fn check_fallback_mask(
    doc: &Document,
    mask: Object,
    components: Option<usize>,
    bits: Option<i64>,
) -> Result<()> {
    match mask {
        Object::Array(values) => {
            let (pairs, rest) = values.as_chunks::<2>();
            if !rest.is_empty() || components.is_some_and(|n| pairs.len() != n) || pairs.is_empty()
            {
                return Err(mark::invalid("Mask"));
            }
            for [low, high] in pairs {
                let lo = mark::value(doc, low)?.as_int();
                let hi = mark::value(doc, high)?.as_int();
                if !matches!((lo, hi), (Some(a), Some(b)) if 0 <= a && a <= b && bits.is_none_or(|bits| b < 1 << bits))
                {
                    return Err(mark::invalid("Mask range"));
                }
            }
            Ok(())
        }
        Object::Stream(mask) => {
            let dict = &mask.dict;
            if mark::required(doc, dict, "Subtype")?.as_name() != Some(b"Image")
                || !image_boolean(doc, dict, "ImageMask")?
            {
                return Err(mark::invalid("Mask stream"));
            }
            let (width, height) = dimensions(doc, dict, 1)?;
            if let Some(bits) = mark::get(doc, dict, "BitsPerComponent")?
                && bits.as_int() != Some(1)
            {
                return Err(mark::invalid("Mask BitsPerComponent"));
            }
            for key in ["ColorSpace", "SMask", "Mask", "SMaskInData"] {
                if mark::get(doc, dict, key)?.is_some() {
                    return Err(mark::invalid(key));
                }
            }
            if let Some(decode) = mark::get(doc, dict, "Decode")?
                && !matches!(
                    mark::numbers(doc, &decode, "Mask Decode")?.as_slice(),
                    [Fixed::ZERO, Fixed::ONE] | [Fixed::ONE, Fixed::ZERO]
                )
            {
                return Err(mark::invalid("Mask Decode"));
            }
            if crate::pdf::filter::image_fallback(doc, &mask)?.is_none() {
                let filters = Filters::from_dict(dict, |v| mark::value(doc, v), false)?;
                samples(&filters, &mask, width, height, 1, 1)?;
            }
            Ok(())
        }
        _ => Err(mark::invalid("Mask")),
    }
}

mod jpx;

#[cfg(test)]
mod tests;
