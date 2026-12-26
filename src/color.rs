//! Colors: the device spaces (docs/adr/0005, 0027), ICCBased by its
//! profile (docs/adr/0066), and CalGray, CalRGB, Lab, Indexed, Separation
//! and DeviceN (docs/adr/0065).
//!
//! The device colors become 8-bit RGB by the conversions of ISO 32000-1
//! 10.3, without ICC profiles; the CIE-based colors and the colors of ICC
//! profiles become sRGB.

use crate::content::RenderingIntent;
use crate::error::{Error, Result};
use crate::fixed::{Fixed, round_shift};
use crate::function::{self, Function, interpolate};
use crate::pdf::{Dict, Document, Object};
use std::sync::Arc;

mod bounds;
mod cie;
mod icc;

pub use bounds::RgbBounds;
pub use cie::{Cie, DisplaySpace, srgb_encode};
pub(crate) use cie::{DisplayTransform, display_p3_profile_data, srgb_decode};
pub(crate) use icc::D50;
#[cfg(test)]
pub(crate) use icc::proof::tests::fixture_profile as fixture_proof_profile;
pub use icc::proof::{ProofDirection, ProofProfile, ProofSample, ProofTable, Simulation};
pub use icc::{Icc, MAX_PROFILE_BYTES};

/// How the colors of ICC profiles are rendered: the rendering intent and
/// the black point compensation of `UseBlackPtComp` (docs/adr/0066).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rendering {
    pub intent: RenderingIntent,
    pub black_point: bool,
}

impl Rendering {
    /// The initial rendering: `RelativeColorimetric`, without black point
    /// compensation (ISO 32000-2 8.6.5.8).
    pub const DEFAULT: Rendering = Rendering {
        intent: RenderingIntent::RelativeColorimetric,
        black_point: false,
    };
}

impl Default for Rendering {
    fn default() -> Rendering {
        Rendering::DEFAULT
    }
}

/// A component from 0 to 1 as 0 to 255: clamped, then `round(x × 255)`, ties to even.
pub fn component(v: Fixed) -> u8 {
    let v = v.clamp(Fixed::ZERO, Fixed::ONE);
    round_shift(i128::from(v.raw()) * 255, 32) as u8
}

/// DeviceGray to RGB (10.3.2).
pub fn gray(g: Fixed) -> [u8; 3] {
    let v = component(g);
    [v, v, v]
}

/// DeviceCMYK to RGB (10.3.5): `R = 255 − min(255, C + K)` and so on.
pub fn cmyk(v: [Fixed; 4]) -> [u8; 3] {
    let [c, m, y, k] = v.map(|x| u16::from(component(x)));
    [c, m, y].map(|x| (255 - (x + k).min(255)) as u8)
}

/// RGB to 8-bit RGB: each component as [`component`] rounds it
/// (docs/adr/0027).
pub fn rgb(v: [Fixed; 3]) -> [u8; 3] {
    v.map(component)
}

/// A device color space, or an ICCBased one, which is read as the device
/// space of its number of components (docs/adr/0027).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Gray,
    Rgb,
    Cmyk,
}

impl Device {
    /// A built-in device space selected by a content operator.
    pub(crate) fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"DeviceGray" => Some(Self::Gray),
            b"DeviceRGB" => Some(Self::Rgb),
            b"DeviceCMYK" => Some(Self::Cmyk),
            _ => None,
        }
    }

    /// The number of components.
    pub fn components(self) -> usize {
        match self {
            Device::Gray => 1,
            Device::Rgb => 3,
            Device::Cmyk => 4,
        }
    }

    /// The RGB of the components, which are as many as [`Device::components`].
    pub fn rgb(self, values: &[Fixed]) -> [u8; 3] {
        match self {
            Device::Gray => gray(values[0]),
            Device::Rgb => rgb([values[0], values[1], values[2]]),
            Device::Cmyk => cmyk([values[0], values[1], values[2], values[3]]),
        }
    }

    /// The RGB of 8-bit components, as many as [`Device::components`]:
    /// the samples of an image (docs/adr/0027). CMYK goes by
    /// `R = 255 − min(255, C + K)` (docs/adr/0005).
    pub fn rgb8(self, v: &[u8]) -> [u8; 3] {
        match self {
            Device::Gray => [v[0]; 3],
            Device::Rgb => [v[0], v[1], v[2]],
            Device::Cmyk => {
                let k = u16::from(v[3]);
                [v[0], v[1], v[2]].map(|c| (255 - (u16::from(c) + k).min(255)) as u8)
            }
        }
    }

    /// The device space of an ICCBased space of `n` components.
    fn of_icc(n: i64) -> Option<Device> {
        match n {
            1 => Some(Device::Gray),
            3 => Some(Device::Rgb),
            4 => Some(Device::Cmyk),
            _ => None,
        }
    }

    /// The name of the default color space of the device space
    /// (ISO 32000-2 8.6.5.6).
    pub fn default_name(self) -> &'static str {
        match self {
            Device::Gray => "DefaultGray",
            Device::Rgb => "DefaultRGB",
            Device::Cmyk => "DefaultCMYK",
        }
    }
}

/// An Indexed space: a table of colors of a base space (8.6.6.3).
#[derive(Debug, PartialEq, Eq)]
pub struct Indexed {
    base: ColorSpace,
    hival: u8,
    /// The RGB of each entry of the table, under the default rendering.
    palette: Vec<[u8; 3]>,
    /// The components of each entry, in the base color space.
    components: Vec<Fixed>,
}

impl Indexed {
    /// The largest index.
    pub fn hival(&self) -> u8 {
        self.hival
    }

    /// The RGB of an entry, which is at most [`Indexed::hival`].
    pub fn entry(&self, index: usize) -> [u8; 3] {
        self.palette[index]
    }

    /// The RGB of an entry under a rendering (docs/adr/0066).
    pub fn entry_with(&self, index: usize, rendering: Rendering) -> Result<[u8; 3]> {
        if !self.base.takes_rendering() || rendering == Rendering::DEFAULT {
            return Ok(self.palette[index]);
        }
        self.base.rgb_with(self.components_at(index), rendering)
    }

    pub(crate) fn components_at(&self, index: usize) -> &[Fixed] {
        let n = self.base.components();
        &self.components[index * n..(index + 1) * n]
    }

    /// The base space.
    pub fn base(&self) -> &ColorSpace {
        &self.base
    }
}

/// The kind of the colorants of a Separation or a DeviceN space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Colorants {
    /// Named colorants, through the alternate space.
    Named,
    /// The Separation `All`: the tint `t` is the gray `1 − t`.
    All,
    /// Every colorant is `None`: nothing is painted.
    None,
}

/// A Separation or a DeviceN space: colorants of a tint transform into an
/// alternate space (8.6.6.4, 8.6.6.5).
#[derive(Debug, PartialEq, Eq)]
pub struct Tint {
    names: Vec<Vec<u8>>,
    attributes: Option<Dict>,
    colorants: Colorants,
    alternate: ColorSpace,
    function: Arc<Function>,
}

impl Tint {
    pub(crate) fn names(&self) -> &[Vec<u8>] {
        &self.names
    }

    pub(crate) fn attributes(&self) -> Option<&Dict> {
        self.attributes.as_ref()
    }
    /// The full-tint alternate from a Golem plate declaration.
    pub(crate) fn plate_alternate(&self) -> Result<[u16; 4]> {
        if self.names.len() != 1 || self.alternate != ColorSpace::Device(Device::Cmyk) {
            return Err(Error::new(
                "a production plate requires a DeviceCMYK Separation alternate",
            ));
        }
        let samples = self.function.eval(&[Fixed::ONE])?;
        if samples
            .iter()
            .any(|sample| !(Fixed::ZERO..=Fixed::ONE).contains(sample))
        {
            return Err(Error::new(
                "a production plate alternate is outside the CMYK range",
            ));
        }
        let samples: [Fixed; 4] = samples
            .try_into()
            .map_err(|_| Error::new("a plate alternate needs four CMYK components"))?;
        Ok(samples.map(crate::transparency::from_fixed))
    }

    pub(crate) fn same_plate_definition(&self, other: &Self) -> bool {
        self.alternate == other.alternate && self.function == other.function
    }

    pub(crate) fn proof_component(
        &self,
        component: usize,
        amount: Fixed,
        profile: &ProofProfile,
    ) -> Result<[Fixed; 3]> {
        let mut values = vec![Fixed::ZERO; self.names.len()];
        values[component] = amount;
        self.alternate
            .proof_xyz(&self.function.eval(&values)?, profile)
    }

    fn rgb(&self, values: &[Fixed], rendering: Rendering) -> Result<[u8; 3]> {
        if self.colorants == Colorants::All {
            return Ok(gray(
                Fixed::ONE.checked_sub(values[0].clamp(Fixed::ZERO, Fixed::ONE))?,
            ));
        }
        self.alternate
            .rgb_with(&self.function.eval(values)?, rendering)
    }
}

/// A color space of the fill, the stroke, or an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorSpace {
    Device(Device),
    Cie(Arc<Cie>),
    /// An ICCBased space of a readable profile (docs/adr/0066).
    Icc(Arc<Icc>),
    Indexed(Arc<Indexed>),
    Separation(Arc<Tint>),
    DeviceN(Arc<Tint>),
}

/// Where a color space is read: the spaces that may hold it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The resources, an image, or a default space: any space.
    Any,
    /// The base of an Indexed space: no Indexed.
    Base,
    /// The alternate of a Separation or a DeviceN: no special space.
    Alternate,
}

fn malformed(what: &str) -> Error {
    Error::new(format!("malformed {what} color space"))
}

impl ColorSpace {
    /// Reads a color space: a device name, or an array of a family
    /// (docs/adr/0027, 0065).
    pub fn load(doc: &Document, obj: &Object) -> Result<ColorSpace> {
        Self::load_cached(doc, obj, &mut function::Cache::default())
    }

    /// [`ColorSpace::load`] that reads each function object once.
    pub fn load_cached(
        doc: &Document,
        obj: &Object,
        cache: &mut function::Cache,
    ) -> Result<ColorSpace> {
        load(doc, obj, cache, Place::Any, false)
    }

    /// Loads a proofing color space without silently replacing ICC profiles.
    pub(crate) fn load_for_proof(
        doc: &Document,
        obj: &Object,
        cache: &mut function::Cache,
    ) -> Result<ColorSpace> {
        load(doc, obj, cache, Place::Any, true)
    }

    /// The number of components of a color.
    pub fn components(&self) -> usize {
        match self {
            ColorSpace::Device(d) => d.components(),
            ColorSpace::Cie(c) => c.components(),
            ColorSpace::Icc(p) => p.components(),
            ColorSpace::Indexed(_) => 1,
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => t.names.len(),
        }
    }

    /// The range of each component: `[0 1]`, but `[0 hival]` for Indexed
    /// and the `Range` of Lab. An image's default `Decode` and a lookup
    /// table map to it.
    pub fn ranges(&self) -> Vec<[Fixed; 2]> {
        match self {
            ColorSpace::Cie(c) => c.ranges(),
            // A profile of Lab takes L*a*b* (ISO 32000-2 8.6.5.5).
            ColorSpace::Icc(p) if p.is_lab() => vec![
                [Fixed::ZERO, Fixed::from_raw(100 << 32)],
                [Fixed::from_raw(-128 << 32), Fixed::from_raw(127 << 32)],
                [Fixed::from_raw(-128 << 32), Fixed::from_raw(127 << 32)],
            ],
            ColorSpace::Indexed(i) => {
                vec![[Fixed::ZERO, Fixed::from_raw(i64::from(i.hival) << 32)]]
            }
            _ => vec![[Fixed::ZERO, Fixed::ONE]; self.components()],
        }
    }

    /// Whether the space paints: not when its colorants are all `None`.
    pub fn visible(&self) -> bool {
        match self {
            ColorSpace::Indexed(i) => i.base.visible(),
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => t.colorants != Colorants::None,
            _ => true,
        }
    }

    /// Whether the color depends on the rendering intent and the black
    /// point compensation: a space of an ICC profile, or a space on one
    /// (docs/adr/0066).
    pub fn takes_rendering(&self) -> bool {
        match self {
            ColorSpace::Icc(_) => true,
            ColorSpace::Indexed(i) => i.base.takes_rendering(),
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => t.alternate.takes_rendering(),
            _ => false,
        }
    }

    /// The components of the color after the space is selected
    /// (ISO 32000-2 8.6): 0, but 1 for Separation and DeviceN, and the
    /// black of CMYK, also of a CMYK profile (docs/adr/0066); Lab clamps
    /// them to its range.
    pub fn initial_values(&self) -> Vec<Fixed> {
        match self {
            ColorSpace::Device(Device::Cmyk) => {
                vec![Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ONE]
            }
            ColorSpace::Icc(p) if p.is_cmyk() => {
                vec![Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ONE]
            }
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => vec![Fixed::ONE; t.names.len()],
            _ => vec![Fixed::ZERO; self.components()],
        }
    }

    /// The RGB of the components, which are as many as
    /// [`ColorSpace::components`], under the default rendering.
    pub fn rgb(&self, values: &[Fixed]) -> Result<[u8; 3]> {
        self.rgb_with(values, Rendering::DEFAULT)
    }

    /// The RGB of the components under a rendering (docs/adr/0066).
    pub fn rgb_with(&self, values: &[Fixed], rendering: Rendering) -> Result<[u8; 3]> {
        match self {
            ColorSpace::Device(d) => Ok(d.rgb(values)),
            ColorSpace::Cie(c) => c.rgb(values),
            ColorSpace::Icc(p) => p.rgb(values, rendering),
            ColorSpace::Indexed(i) => {
                let index = values[0].round().clamp(0, i64::from(i.hival));
                i.entry_with(index as usize, rendering)
            }
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => t.rgb(values, rendering),
        }
    }

    /// Media-relative XYZ for a proofing color. The RGB renderer uses its
    /// existing color transformations (docs/adr/0066).
    pub(crate) fn proof_xyz(&self, values: &[Fixed], profile: &ProofProfile) -> Result<[Fixed; 3]> {
        match self {
            ColorSpace::Device(Device::Gray) => {
                let g = values[0].clamp(Fixed::ZERO, Fixed::ONE);
                let [x, y, z] = icc::D50.map(|v| v.checked_mul(g));
                Ok([x?, y?, z?])
            }
            ColorSpace::Device(Device::Cmyk) => {
                let v = [0, 1, 2, 3].map(|i| crate::transparency::from_fixed(values[i]));
                profile.cmyk_to_xyz(v)
            }
            ColorSpace::Device(Device::Rgb) => cie::srgb_xyz([values[0], values[1], values[2]]),
            ColorSpace::Cie(c) => c.proof_xyz(values),
            ColorSpace::Icc(p) => p.proof_xyz(values),
            ColorSpace::Indexed(i) => {
                let index = values[0].round().clamp(0, i64::from(i.hival)) as usize;
                i.base.proof_xyz(i.components_at(index), profile)
            }
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => {
                t.alternate.proof_xyz(&t.function.eval(values)?, profile)
            }
        }
    }

    /// The color that the components paint: none if the space does not
    /// paint (docs/adr/0065).
    pub fn paint(&self, values: &[Fixed], rendering: Rendering) -> Result<Option<[u8; 3]>> {
        if !self.visible() {
            return Ok(None);
        }
        self.rgb_with(values, rendering).map(Some)
    }

    /// The color after the space is selected.
    pub fn initial(&self, rendering: Rendering) -> Result<Option<[u8; 3]>> {
        match self {
            // Black, whatever the device (ISO 32000-1 8.6.3).
            ColorSpace::Device(_) => Ok(Some([0, 0, 0])),
            _ => self.paint(&self.initial_values(), rendering),
        }
    }

    /// The color of `scn` or `SCN` (`op`): as many components as the
    /// space has.
    pub fn scn(&self, op: &str, values: &[Fixed], rendering: Rendering) -> Result<Option<[u8; 3]>> {
        if values.len() != self.components() {
            return Err(Error::new(format!(
                "{op} with {} components for a color space of {}",
                values.len(),
                self.components()
            )));
        }
        self.paint(values, rendering)
    }

    /// The color of `sc` or `SC` (`op`), which take no Separation and no
    /// DeviceN (ISO 32000-2 8.6.8).
    pub fn sc(&self, op: &str, values: &[Fixed], rendering: Rendering) -> Result<Option<[u8; 3]>> {
        let family = match self {
            ColorSpace::Separation(_) => "Separation",
            ColorSpace::DeviceN(_) => "DeviceN",
            _ => return self.scn(op, values, rendering),
        };
        Err(Error::new(format!(
            "unsupported {op} with a {family} color space"
        )))
    }
}

fn load(
    doc: &Document,
    obj: &Object,
    cache: &mut function::Cache,
    place: Place,
    proof: bool,
) -> Result<ColorSpace> {
    let space = doc.resolve(obj)?;
    let unsupported = |what: &str| {
        let prefix = match place {
            Place::Any => "unsupported ColorSpace",
            Place::Base => "unsupported base color space",
            Place::Alternate => "unsupported alternate color space",
        };
        Error::new(format!("{prefix} {what}"))
    };
    let items = match &space {
        Object::Name(n) => {
            return Device::from_name(n)
                .map(ColorSpace::Device)
                .ok_or_else(|| unsupported(&space.describe()));
        }
        Object::Array(a) => a.as_slice(),
        other => return Err(unsupported(&other.describe())),
    };
    let family = items.first().and_then(Object::as_name).unwrap_or_default();
    let family_name = String::from_utf8_lossy(family).into_owned();
    match family {
        b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" if items.len() == 1 => Ok(ColorSpace::Device(
            Device::from_name(family).expect("a device name"),
        )),
        b"ICCBased" => {
            let [_, stream] = items else {
                return Err(malformed("ICCBased"));
            };
            icc_based(doc, stream, cache, proof)
        }
        b"CalGray" | b"CalRGB" | b"Lab" => {
            let [_, params] = items else {
                return Err(malformed(&family_name));
            };
            Ok(ColorSpace::Cie(Arc::new(Cie::load(doc, family, params)?)))
        }
        b"Indexed" if place == Place::Any => {
            let [_, base, hival, lookup] = items else {
                return Err(malformed("Indexed"));
            };
            indexed(doc, base, hival, lookup, cache, proof)
        }
        b"Separation" | b"DeviceN" if place != Place::Alternate => tint(doc, items, cache, proof),
        _ => Err(unsupported(&family_name)),
    }
}

/// Reads `[/ICCBased stream]`: the profile of the stream, read once for
/// each reference, or its `Alternate`, or the device space of its `N` when
/// the profile cannot be read (docs/adr/0066).
fn icc_based(
    doc: &Document,
    stream: &Object,
    cache: &mut function::Cache,
    proof: bool,
) -> Result<ColorSpace> {
    let stream_object = match doc.resolve(stream)? {
        Object::Stream(s) => s,
        _ => return Err(malformed("ICCBased")),
    };
    let dict = &stream_object.dict;
    let n = doc
        .get(dict, "N")?
        .ok_or_else(|| Error::new("an ICCBased color space without N"))?;
    let device = n
        .as_int()
        .and_then(Device::of_icc)
        .ok_or_else(|| Error::new(format!("unsupported ICCBased with N {}", n.describe())))?;
    if proof {
        let bytes = doc.stream_data_with_limit(&stream_object, MAX_PROFILE_BYTES)?;
        return Icc::parse_for_proof(&bytes, device.components())
            .map(|profile| ColorSpace::Icc(Arc::new(profile)))
            .ok_or_else(|| Error::new("the ICCBased profile cannot be used for proofing"));
    }
    let number = match stream {
        Object::Ref(r) => Some(r.num),
        _ => None,
    };
    let profile = doc.icc_profile(number, || {
        doc.stream_data_with_limit(&stream_object, MAX_PROFILE_BYTES)
            .ok()
            .and_then(|data| Icc::parse(&data, device.components()))
    });
    if let Some(profile) = profile {
        return Ok(ColorSpace::Icc(profile));
    }
    let alternate = doc
        .get(dict, "Alternate")
        .ok()
        .flatten()
        .and_then(|a| load(doc, &a, cache, Place::Alternate, false).ok())
        .filter(|a| a.components() == device.components());
    Ok(alternate.unwrap_or(ColorSpace::Device(device)))
}

fn indexed(
    doc: &Document,
    base: &Object,
    hival: &Object,
    lookup: &Object,
    cache: &mut function::Cache,
    proof: bool,
) -> Result<ColorSpace> {
    let base = load(doc, base, cache, Place::Base, proof)?;
    let hival = doc
        .resolve(hival)?
        .as_int()
        .and_then(|h| u8::try_from(h).ok())
        .ok_or_else(|| Error::new("malformed hival of an Indexed color space"))?;
    let n = base.components();
    let size = (usize::from(hival) + 1) * n;
    let table = match doc.resolve(lookup)? {
        Object::String(s) => s,
        Object::Stream(s) => doc.stream_data(&s)?,
        other => {
            return Err(Error::new(format!(
                "unsupported lookup table of an Indexed color space: {}",
                other.describe()
            )));
        }
    };
    if table.len() != size {
        return Err(Error::new(
            "the lookup table of an Indexed color space does not have (hival + 1) × n bytes",
        ));
    }
    let ranges = base.ranges();
    let last = Fixed::from_int(255)?;
    let components = table[..size]
        .chunks_exact(n)
        .flat_map(|entry| entry.iter().zip(&ranges))
        .map(|(&b, &[lo, hi])| {
            interpolate(Fixed::from_int(i64::from(b))?, Fixed::ZERO, last, lo, hi)
        })
        .collect::<Result<Vec<_>>>()?;
    let palette = components
        .chunks_exact(n)
        .map(|values| base.rgb(values))
        .collect::<Result<Vec<_>>>()?;
    Ok(ColorSpace::Indexed(Arc::new(Indexed {
        base,
        hival,
        palette,
        components,
    })))
}

/// Reads `[/Separation name alternate tintTransform]` or
/// `[/DeviceN names alternate tintTransform attributes?]`.
fn tint(
    doc: &Document,
    items: &[Object],
    cache: &mut function::Cache,
    proof: bool,
) -> Result<ColorSpace> {
    let device_n = items[0].as_name() == Some(b"DeviceN");
    let family = if device_n { "DeviceN" } else { "Separation" };
    let (names, alternate, function, attributes) = match items {
        [_, names, alternate, function] => (names, alternate, function, None),
        [_, names, alternate, function, attributes] if device_n => {
            let Object::Dict(attributes) = doc.resolve(attributes)? else {
                return Err(malformed(family));
            };
            (names, alternate, function, Some(attributes))
        }
        _ => return Err(malformed(family)),
    };
    let names: Vec<Vec<u8>> = if device_n {
        match doc.resolve(names)? {
            Object::Array(a) if !a.is_empty() => a
                .iter()
                .map(|n| {
                    doc.resolve(n)?
                        .as_name()
                        .map(<[u8]>::to_vec)
                        .ok_or_else(|| malformed(family))
                })
                .collect::<Result<_>>()?,
            _ => return Err(malformed(family)),
        }
    } else {
        vec![
            doc.resolve(names)?
                .as_name()
                .map(<[u8]>::to_vec)
                .ok_or_else(|| malformed(family))?,
        ]
    };
    let colorants = if names.iter().all(|n| n == b"None") {
        Colorants::None
    } else if !device_n && names[0] == b"All" {
        Colorants::All
    } else {
        Colorants::Named
    };
    let alternate = load(doc, alternate, cache, Place::Alternate, proof)?;
    let function = Function::load_cached(doc, function, cache)?;
    if function.inputs() != names.len() {
        return Err(Error::new(format!(
            "the tint transform does not take the {} components of the {family} color space",
            names.len()
        )));
    }
    if function.outputs() != alternate.components() {
        return Err(Error::new(
            "the tint transform does not have the components of the alternate color space",
        ));
    }
    let space = Arc::new(Tint {
        names,
        attributes,
        colorants,
        alternate,
        function,
    });
    Ok(if device_n {
        ColorSpace::DeviceN(space)
    } else {
        ColorSpace::Separation(space)
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod adr0065_tests;

#[cfg(test)]
pub(crate) mod adr0066_tests;
