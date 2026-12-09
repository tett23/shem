//! The images of `JPXDecode` (docs/adr/0071): the colour space of the
//! dictionary or of the JP2 header, the palette, and the opacity of
//! `SMaskInData`.

use super::{KEYS, Mask, Picture, Space, dimensions, eight_bits, soft_mask, unsupported};
use crate::color::Device;
use crate::content::MAX_COMPONENTS;
use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::function::interpolate;
use crate::jpx::{self, Colour};
use crate::pdf::filter::Filters;
use crate::pdf::{Dict, Document, MAX_STREAM_BYTES, Object, Stream};
use std::collections::HashMap;

/// Whether the last filter of an image is `JPXDecode`. A malformed
/// `Filter` is left to the reader of other images, which reports it.
pub(super) fn uses_jpx(doc: &Document, dict: &Dict) -> bool {
    let last = match doc.get(dict, "Filter") {
        Ok(Some(Object::Array(a))) => a.last().cloned(),
        Ok(Some(name)) => Some(name),
        _ => None,
    };
    last.and_then(|name| doc.resolve(&name).ok())
        .is_some_and(|name| name.as_name() == Some(b"JPXDecode"))
}

/// Checks the keys of a JPX image: those of [`KEYS`], `SMaskInData`,
/// `Interpolate` false and `ImageMask` false.
fn check_keys(doc: &Document, dict: &Dict) -> Result<()> {
    if doc.get(dict, "ImageMask")? == Some(Object::Bool(true)) {
        return Err(Error::new("unsupported ImageMask with JPXDecode"));
    }
    dict.iter().try_for_each(|(k, v)| {
        if KEYS.iter().any(|(key, _)| *key == k.as_slice()) || k == b"SMaskInData" {
            return Ok(());
        }
        if (k == b"ImageMask" || k == b"Interpolate") && *v == Object::Bool(false) {
            return Ok(());
        }
        Err(unsupported(&String::from_utf8_lossy(k), v))
    })
}

/// Reads and decodes a JPX image XObject.
pub(super) fn load(doc: &Document, stream: &Stream) -> Result<Picture> {
    let dict = &stream.dict;
    check_keys(doc, dict)?;
    let embedded = match doc.get(dict, "SMaskInData")? {
        None => 0,
        Some(Object::Int(n @ 0..=2)) => n,
        Some(other) => return Err(unsupported("SMaskInData", &other)),
    };
    if embedded != 0 && dict.get(b"SMask".as_slice()).is_some() {
        return Err(Error::new("SMask with SMaskInData"));
    }
    let space = doc
        .get(dict, "ColorSpace")?
        .map(|s| Space::load(doc, &s))
        .transpose()?;
    let (width, height) = dimensions(doc, dict, 1)?;
    let filters = Filters::from_dict(dict, |o| doc.resolve(o), true)?;
    let bytes = filters.bytes(stream, MAX_STREAM_BYTES, MAX_STREAM_BYTES)?;
    let image = jpx::decode(&bytes)?;
    let check = |key: &str, dict: usize, image: usize| {
        if dict != image {
            return Err(Error::new(format!(
                "{key} {dict} of the image does not match the JPEG 2000 image ({image})"
            )));
        }
        Ok(())
    };
    check("Width", width, image.width)?;
    check("Height", height, image.height)?;
    let indexed = matches!(space, Some((Space::Indexed { .. }, _)));
    let channels = image.channels(space.is_none(), !indexed)?;
    let (space, visible) = match space {
        Some(space) => space,
        None => (
            Space::Device(match (channels.colour, channels.colours.len()) {
                (Some(Colour::Gray), _) | (_, 1 | 2) => Device::Gray,
                (Some(Colour::Srgb | Colour::Sycc), _) | (_, 3) => Device::Rgb,
                (Some(Colour::Cmyk), _) | (_, 4) => Device::Cmyk,
                (_, n) => {
                    return Err(Error::new(format!(
                        "unsupported JPEG 2000 image of {n} colour channels"
                    )));
                }
            }),
            true,
        ),
    };
    let n = space.components();
    if channels.colours.len() < n {
        return Err(Error::new(format!(
            "the color space of the image has {n} components but the JPEG 2000 image {}",
            channels.colours.len()
        )));
    }
    let colours = &channels.colours[..n];
    let opacity: Option<Vec<u8>> = channels
        .opacity
        .as_ref()
        .filter(|_| embedded != 0)
        .map(|a| {
            a.samples
                .iter()
                .map(|&v| eight_bits(u32::from(v), u32::from(a.precision)))
                .collect()
        });
    let premultiplied = embedded == 2;
    let ranges = match &space {
        Space::Other(other) => other.ranges(),
        _ => Vec::new(),
    };
    let last = Fixed::from_int(255)?;
    // The colors of the samples of another space, computed once each.
    let mut colors: HashMap<Vec<u8>, [u8; 3]> = HashMap::new();
    let mut rgb = vec![0u8; width * height * 3];
    rgb.as_chunks_mut::<3>()
        .0
        .iter_mut()
        .enumerate()
        .try_for_each(|(i, out)| {
            if let Space::Indexed { hival, palette } = &space {
                let index = usize::from(colours[0].samples[i]);
                if index > usize::from(*hival) {
                    return Err(Error::new(format!(
                        "index {index} out of range of an Indexed color space of hival {hival}"
                    )));
                }
                out.copy_from_slice(&palette[index]);
                return Ok(());
            }
            let mut comps = [0u8; MAX_COMPONENTS];
            colours.iter().zip(comps.iter_mut()).for_each(|(c, o)| {
                *o = eight_bits(u32::from(c.samples[i]), u32::from(c.precision));
            });
            if let (true, Some(alpha)) = (premultiplied, &opacity) {
                let a = u32::from(alpha[i]);
                comps[..n].iter_mut().for_each(|c| {
                    *c = (u32::from(*c) * 255 + a / 2)
                        .checked_div(a)
                        .map_or(0, |v| v.min(255) as u8);
                });
            }
            let color = match &space {
                Space::Device(d) => d.rgb8(&comps[..n]),
                Space::Other(other) => match colors.get(&comps[..n]) {
                    Some(&color) => color,
                    None => {
                        let values = comps[..n]
                            .iter()
                            .zip(&ranges)
                            .map(|(&c, &[lo, hi])| {
                                interpolate(
                                    Fixed::from_int(i64::from(c))?,
                                    Fixed::ZERO,
                                    last,
                                    lo,
                                    hi,
                                )
                            })
                            .collect::<Result<Vec<_>>>()?;
                        let color = other.rgb(&values)?;
                        colors.insert(comps[..n].to_vec(), color);
                        color
                    }
                },
                Space::Indexed { .. } => unreachable!("handled above"),
            };
            out.copy_from_slice(&color);
            Ok(())
        })?;
    // A space whose colorants are all None paints nothing (docs/adr/0065).
    let opacity = if visible {
        opacity
    } else {
        Some(vec![0; width * height])
    };
    let mask = match opacity {
        Some(alpha) => Some(Mask {
            width,
            height,
            alpha,
        }),
        None => soft_mask(doc, dict)?,
    };
    Ok(Picture::new(width, height, rgb, mask))
}
