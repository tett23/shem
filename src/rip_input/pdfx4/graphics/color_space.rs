//! Resolves effective graphics colour spaces and classifies blend spaces.

use crate::error::{Error, Result};
use crate::pdf::{Dict, Document, Object};

use super::{MAX_BYTES, MAX_DEPTH, Verdict};

#[derive(Clone, Copy)]
pub(super) enum Device {
    Gray,
    Rgb,
    Cmyk,
}

impl Device {
    fn new(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"DeviceGray" => Self::Gray,
            b"DeviceRGB" => Self::Rgb,
            b"DeviceCMYK" => Self::Cmyk,
            _ => return None,
        })
    }

    fn default_key(self) -> &'static str {
        match self {
            Self::Gray => "DefaultGray",
            Self::Rgb => "DefaultRGB",
            Self::Cmyk => "DefaultCMYK",
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Gray => "DeviceGray",
            Self::Rgb => "DeviceRGB",
            Self::Cmyk => "DeviceCMYK",
        }
    }

    /// Whether an output condition of this model allows the color space
    /// (ISO 15930-7:2010 6.4.3.2, docs/adr/0150).
    pub(super) fn matches(self, condition: [u8; 4]) -> bool {
        condition == self.model() || (condition == *b"CMYK" && matches!(self, Self::Gray))
    }

    pub(super) fn model(self) -> [u8; 4] {
        match self {
            Self::Gray => *b"GRAY",
            Self::Rgb => *b"RGB ",
            Self::Cmyk => *b"CMYK",
        }
    }
}

#[derive(Clone)]
pub(super) enum Space {
    Device(Device),
    Calibrated,
    Icc { stream: Object, components: i64 },
    Indexed(Box<Self>),
    Pattern(Option<Box<Self>>),
    Lab,
    Spot,
}

impl Space {
    pub(super) fn profile(&self) -> Option<&Object> {
        match self {
            Self::Icc { stream, .. } => Some(stream),
            Self::Indexed(base) | Self::Pattern(Some(base)) => base.profile(),
            _ => None,
        }
    }

    /// The device color space of the colors, which an Indexed space takes
    /// from its base. A Pattern space has none of its own.
    pub(super) fn device(&self) -> Option<Device> {
        match self {
            Self::Device(device) => Some(*device),
            Self::Indexed(base) => base.device(),
            _ => None,
        }
    }

    pub(super) fn four_icc(&self) -> bool {
        // Indexed colours inherit the rules of their underlying colour space.
        match self {
            Self::Icc { components: 4, .. } => true,
            Self::Indexed(base) => base.four_icc(),
            _ => false,
        }
    }
}

pub(super) fn space(
    doc: &Document,
    resources: &Dict,
    selected: &Object,
    remap: bool,
    depth: usize,
) -> Result<Space> {
    if depth == MAX_DEPTH {
        return Err(Error::new("color space nesting too deep"));
    }
    let value = doc.resolve(selected)?;
    match value {
        Object::Name(name) => {
            if let Some(device) = Device::new(&name) {
                let colors = if remap {
                    doc.get_dict(resources, "ColorSpace")?
                } else {
                    None
                };
                if let Some(default) =
                    colors.and_then(|mut colors| colors.remove(device.default_key().as_bytes()))
                {
                    return space(doc, resources, &default, false, depth + 1);
                }
                return Ok(Space::Device(device));
            }
            if name == b"Pattern" {
                return Ok(Space::Pattern(None));
            }
            let colors = doc.get_dict(resources, "ColorSpace")?.unwrap_or_default();
            let named = colors
                .get(&name)
                .ok_or_else(|| Error::new("color space resource is missing"))?;
            space(doc, resources, named, remap, depth + 1)
        }
        Object::Array(items) => {
            let kind = items.first().and_then(Object::as_name);
            let argument = || {
                items
                    .get(1)
                    .ok_or_else(|| Error::new("color space argument is missing"))
            };
            let base =
                |object: &Object| space(doc, resources, object, remap, depth + 1).map(Box::new);
            match kind {
                Some(b"CalGray" | b"CalRGB") => Ok(Space::Calibrated),
                Some(b"Lab") => Ok(Space::Lab),
                Some(b"Separation" | b"DeviceN") => Ok(Space::Spot),
                Some(b"Indexed") => Ok(Space::Indexed(base(argument()?)?)),
                Some(b"Pattern") => Ok(Space::Pattern(items.get(1).map(base).transpose()?)),
                Some(b"ICCBased") => {
                    let stream = argument()?.clone();
                    let resolved = doc.resolve(&stream)?;
                    let Object::Stream(profile) = resolved else {
                        return Err(Error::new("ICCBased profile is not a stream"));
                    };
                    let Some(Object::Int(components @ (1 | 3 | 4))) =
                        doc.get(&profile.dict, "N")?
                    else {
                        return Err(Error::new(
                            "ICCBased profile has no supported component count",
                        ));
                    };
                    Ok(Space::Icc { stream, components })
                }
                _ => Err(Error::new("unsupported color space in graphics inspection")),
            }
        }
        _ => Err(Error::new("malformed color space in graphics inspection")),
    }
}

pub(super) fn blending_profile(doc: &Document, value: &Object) -> (Verdict, &'static str) {
    // A proof LUT is a renderer implementation detail. Look at the declared
    // profile model and transformations rather than asking the proof engine.
    let Ok(Object::Stream(stream)) = doc.resolve(value) else {
        return (
            Verdict::Indeterminate,
            "cannot read the transparency blending ICC profile stream",
        );
    };
    let Ok(data) = doc.stream_data_with_limit(&stream, MAX_BYTES) else {
        return (
            Verdict::Indeterminate,
            "cannot decode the transparency blending ICC profile stream",
        );
    };
    match data.get(16..20) {
        Some(b"GRAY" | b"RGB " | b"CMYK") if data.get(36..40) == Some(b"acsp") => {}
        Some(_) if data.get(36..40) == Some(b"acsp") => {
            return (
                Verdict::Violation,
                "ICC model is not permitted as a transparency blending color space",
            );
        }
        _ => {
            return (
                Verdict::Indeterminate,
                "cannot establish the transparency blending ICC model",
            );
        }
    }
    let count = data
        .get(128..132)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(u32::from_be_bytes);
    let tags = data
        .get(132..)
        .and_then(|tags| tags.get(..usize::try_from(count?).ok()?.checked_mul(12)?));
    let Some(tags) = tags else {
        return (
            Verdict::Indeterminate,
            "cannot establish bidirectional transforms for transparency blending",
        );
    };
    let has = |name: &[u8; 4]| tags.as_chunks::<12>().0.iter().any(|tag| &tag[..4] == name);
    let lut = [b"A2B0", b"A2B1", b"A2B2"].iter().any(|name| has(name))
        && [b"B2A0", b"B2A1", b"B2A2"].iter().any(|name| has(name));
    let matrix = data.get(16..20) == Some(b"RGB ")
        && [b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"]
            .iter()
            .all(|name| has(name));
    let monochrome = data.get(16..20) == Some(b"GRAY") && has(b"kTRC");
    if lut || matrix || monochrome {
        (
            Verdict::Satisfied,
            "blending ICC profile supplies both transform directions",
        )
    } else {
        (
            Verdict::Indeterminate,
            "cannot establish bidirectional transforms for transparency blending",
        )
    }
}
