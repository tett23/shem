//! JPEG 2000 (ITU-T T.800 | ISO/IEC 15444-1) for `JPXDecode` streams
//! (docs/adr/0071).
//!
//! The decoder reads a JP2 file or a bare codestream: every progression
//! order, tiles, precincts and code-blocks, the code-block styles, the
//! reversible 5/3 and the irreversible 9/7 wavelets, the component
//! transforms, the quantizations, the region of interest by max-shift,
//! subsampled components and 1 to 16 bits. It decodes the highest
//! resolution and every quality layer. Every computation is in integers:
//! the 9/7 and the irreversible component transform in fixed point.
//!
//! Of the boxes of JP2 and JPX it reads the colour boxes of `jp2h`
//! (`colr`, `pclr`, `cmap`, `cdef`) and the codestream `jp2c`, and skips
//! the others. The extensions of Part 2 and of the later parts are the
//! error `unsupported JPEG 2000 extension`.

mod codestream;
mod dwt;
mod t1;
mod tile;

#[cfg(test)]
pub(crate) mod tests;

use crate::error::{Error, Result};

/// The most samples along a side of an image.
pub const MAX_SIDE: u64 = 1 << 16;
/// The most tiles of an image.
pub const MAX_TILES: u64 = 1 << 16;
/// The most code-blocks (and precincts) of an image.
pub const MAX_BLOCKS: u64 = 1 << 22;

fn corrupt(what: &str) -> Error {
    Error::new(format!("corrupt JPEG 2000 data: {what}"))
}

fn extension() -> Error {
    Error::new("unsupported JPEG 2000 extension")
}

fn too_large() -> Error {
    Error::new("JPEG 2000 image too large")
}

/// The samples of a component of the codestream, unsigned (a signed
/// component is shifted by `2^(p − 1)` as an unsigned one is, ISO
/// 32000-1 7.4.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plane {
    /// The first sample on the component's grid, `ceil(XOsiz / XRsiz)`.
    pub x0: u64,
    pub y0: u64,
    pub width: usize,
    pub height: usize,
    pub dx: u64,
    pub dy: u64,
    pub precision: u8,
    pub samples: Vec<u16>,
}

/// The colour space of a `colr` box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Gray,
    Srgb,
    Sycc,
    Cmyk,
    /// Another enumerated space, or an ICC profile of another space.
    Other,
}

/// A palette (`pclr`): the precision of each column and the entries.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Palette {
    precisions: Vec<u8>,
    /// `entries × columns` values.
    values: Vec<u16>,
}

/// A decoded image and the colour boxes of its JP2 header.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    x0: u64,
    y0: u64,
    pub planes: Vec<Plane>,
    colour: Option<Colour>,
    palette: Option<Palette>,
    /// The `cmap` entries: component, mapping type, palette column.
    mapping: Option<Vec<(u16, u8, u8)>>,
    /// The `cdef` entries: channel, type, association.
    definitions: Option<Vec<(u16, u16, u16)>>,
}

/// A channel of the image at its full size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub precision: u8,
    /// `width × height` samples, row by row.
    pub samples: Vec<u16>,
}

/// The channels of an image: its colours, in order, and its opacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channels {
    pub colours: Vec<Channel>,
    pub opacity: Option<Channel>,
    /// The colour space of the `colr` box, when it is used.
    pub colour: Option<Colour>,
}

struct Boxes<'a> {
    codestream: Option<&'a [u8]>,
    colour: Option<Colour>,
    palette: Option<Palette>,
    mapping: Option<Vec<(u16, u8, u8)>>,
    definitions: Option<Vec<(u16, u16, u16)>>,
}

/// The boxes of `data`: `(type, contents)`.
fn boxes(mut data: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        if data.len() < 8 {
            return Err(corrupt("box header"));
        }
        let length = u64::from(u32::from_be_bytes([data[0], data[1], data[2], data[3]]));
        let kind = [data[4], data[5], data[6], data[7]];
        let (header, length) = match length {
            0 => (8, data.len() as u64),
            1 => {
                let x = data.get(8..16).ok_or_else(|| corrupt("box header"))?;
                (16, u64::from_be_bytes(x.try_into().expect("8 bytes")))
            }
            n => (8, n),
        };
        if length < header as u64 || length > data.len() as u64 {
            return Err(corrupt("box length"));
        }
        out.push((kind, &data[header..length as usize]));
        data = &data[length as usize..];
    }
    Ok(out)
}

fn read_colour(b: &[u8]) -> Option<Colour> {
    match *b.first()? {
        1 => {
            let cs = u32::from_be_bytes(b.get(3..7)?.try_into().ok()?);
            Some(match cs {
                16 => Colour::Srgb,
                17 => Colour::Gray,
                18 => Colour::Sycc,
                12 => Colour::Cmyk,
                _ => Colour::Other,
            })
        }
        2 | 3 => {
            let profile = b.get(3..)?;
            Some(match profile.get(16..20)? {
                b"GRAY" => Colour::Gray,
                b"RGB " => Colour::Srgb,
                b"CMYK" => Colour::Cmyk,
                _ => Colour::Other,
            })
        }
        _ => None,
    }
}

fn read_palette(b: &[u8]) -> Result<Palette> {
    let bad = || corrupt("pclr");
    let entries = usize::from(u16::from_be_bytes([
        *b.first().ok_or_else(bad)?,
        *b.get(1).ok_or_else(bad)?,
    ]));
    let columns = usize::from(*b.get(2).ok_or_else(bad)?);
    let precisions: Vec<u8> = b
        .get(3..3 + columns)
        .ok_or_else(bad)?
        .iter()
        .map(|p| (p & 0x7F) + 1)
        .collect();
    if entries == 0 || entries > 1024 || columns == 0 {
        return Err(bad());
    }
    if let Some(p) = precisions.iter().find(|&&p| p > 16) {
        return Err(Error::new(format!("unsupported JPEG 2000 precision {p}")));
    }
    let widths: Vec<usize> = precisions
        .iter()
        .map(|&p| usize::from(p).div_ceil(8))
        .collect();
    let row: usize = widths.iter().sum();
    let data = b
        .get(3 + columns..3 + columns + row * entries)
        .ok_or_else(bad)?;
    let values = data
        .chunks_exact(row)
        .flat_map(|entry| {
            let mut at = 0;
            widths
                .iter()
                .zip(&precisions)
                .map(|(&w, &p)| {
                    let v = entry[at..at + w]
                        .iter()
                        .fold(0u32, |acc, &x| acc << 8 | u32::from(x));
                    at += w;
                    (v & ((1u32 << p) - 1)) as u16
                })
                .collect::<Vec<_>>()
        })
        .collect();
    Ok(Palette { precisions, values })
}

fn read_header(b: &[u8], out: &mut Boxes) -> Result<()> {
    for (kind, contents) in boxes(b)? {
        match &kind {
            b"colr" => {
                if out.colour.is_none() {
                    out.colour = read_colour(contents);
                }
            }
            b"pclr" => out.palette = Some(read_palette(contents)?),
            b"cmap" => {
                out.mapping = Some(
                    contents
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|e| (u16::from_be_bytes([e[0], e[1]]), e[2], e[3]))
                        .collect(),
                )
            }
            b"cdef" => {
                let n = usize::from(u16::from_be_bytes([
                    *contents.first().ok_or_else(|| corrupt("cdef"))?,
                    *contents.get(1).ok_or_else(|| corrupt("cdef"))?,
                ]));
                let entries = contents.get(2..2 + 6 * n).ok_or_else(|| corrupt("cdef"))?;
                out.definitions = Some(
                    entries
                        .as_chunks::<6>()
                        .0
                        .iter()
                        .map(|e| {
                            (
                                u16::from_be_bytes([e[0], e[1]]),
                                u16::from_be_bytes([e[2], e[3]]),
                                u16::from_be_bytes([e[4], e[5]]),
                            )
                        })
                        .collect(),
                );
            }
            _ => {}
        }
    }
    Ok(())
}

/// The codestream and the colour boxes of a JP2 file, or a bare
/// codestream.
fn container(data: &[u8]) -> Result<Boxes<'_>> {
    let mut out = Boxes {
        codestream: None,
        colour: None,
        palette: None,
        mapping: None,
        definitions: None,
    };
    if data.starts_with(&[0xFF, 0x4F]) {
        out.codestream = Some(data);
        return Ok(out);
    }
    if data.get(4..12) != Some(b"jP  \r\n\x87\n") {
        return Err(corrupt("neither a JP2 file nor a codestream"));
    }
    for (kind, contents) in boxes(data)? {
        match &kind {
            b"jp2h" => read_header(contents, &mut out)?,
            b"jp2c" if out.codestream.is_none() => out.codestream = Some(contents),
            _ => {}
        }
    }
    if out.codestream.is_none() {
        return Err(corrupt("no codestream"));
    }
    Ok(out)
}

/// Decodes a JP2 file or a codestream (docs/adr/0071).
pub fn decode(data: &[u8]) -> Result<Image> {
    let boxes = container(data)?;
    let cs = codestream::parse(boxes.codestream.expect("a codestream"))?;
    let size = &cs.size;
    let mut planes = size
        .components
        .iter()
        .map(|c| {
            let x0 = size.x0.div_ceil(c.dx);
            let y0 = size.y0.div_ceil(c.dy);
            let width = (size.x1.div_ceil(c.dx) - x0) as usize;
            let height = (size.y1.div_ceil(c.dy) - y0) as usize;
            (x0, y0, width, height, c)
        })
        .collect::<Vec<_>>();
    let total = planes
        .iter()
        .try_fold(0u64, |acc, p| acc.checked_add((p.2 * p.3) as u64))
        .ok_or_else(crate::jpeg::too_large)?;
    if total > crate::jpeg::MAX_SAMPLES {
        return Err(crate::jpeg::too_large());
    }
    let mut planes: Vec<Plane> = planes
        .drain(..)
        .map(|(x0, y0, width, height, c)| Plane {
            x0,
            y0,
            width,
            height,
            dx: c.dx,
            dy: c.dy,
            precision: c.precision,
            samples: vec![0; width * height],
        })
        .collect();
    let mut budget = MAX_BLOCKS;
    (0..cs.tiles.len()).try_for_each(|t| tile::decode(&cs, t, &mut budget, &mut planes))?;
    Ok(Image {
        width: (size.x1 - size.x0) as usize,
        height: (size.y1 - size.y0) as usize,
        x0: size.x0,
        y0: size.y0,
        planes,
        colour: boxes.colour,
        palette: boxes.palette,
        mapping: boxes.mapping,
        definitions: boxes.definitions,
    })
}

impl Image {
    /// The plane `c` at the full size of the image, each sample from the
    /// sample of the plane whose area covers it.
    fn full(&self, c: usize) -> Result<(u8, Vec<u16>)> {
        let plane = self
            .planes
            .get(c)
            .ok_or_else(|| corrupt("component index"))?;
        if plane.width == 0 || plane.height == 0 {
            return Err(corrupt("empty component"));
        }
        let index =
            |v: u64, d: u64, o: u64, n: usize| ((v / d).saturating_sub(o) as usize).min(n - 1);
        let columns: Vec<usize> = (0..self.width as u64)
            .map(|x| index(self.x0 + x, plane.dx, plane.x0, plane.width))
            .collect();
        let samples = (0..self.height as u64)
            .flat_map(|y| {
                let row = index(self.y0 + y, plane.dy, plane.y0, plane.height) * plane.width;
                columns.iter().map(move |&i| plane.samples[row + i])
            })
            .collect();
        Ok((plane.precision, samples))
    }

    /// The channels of the image. With `header` the `colr` box sets the
    /// colour space and sYCC is turned to RGB; with `palette` the `pclr`
    /// and `cmap` boxes map the components. The `cdef` box orders the
    /// colours and picks the opacity.
    pub fn channels(&self, header: bool, palette: bool) -> Result<Channels> {
        let mut channels: Vec<Channel> = match (&self.palette, palette) {
            (Some(pclr), true) => {
                let columns = pclr.precisions.len();
                let mapping = self
                    .mapping
                    .clone()
                    .unwrap_or_else(|| (0..columns).map(|i| (0, 1, i as u8)).collect());
                mapping
                    .iter()
                    .map(|&(cmp, kind, column)| {
                        let (precision, samples) = self.full(usize::from(cmp))?;
                        if kind == 0 {
                            return Ok(Channel { precision, samples });
                        }
                        let column = usize::from(column);
                        if column >= columns {
                            return Err(corrupt("cmap"));
                        }
                        let entries = pclr.values.len() / columns;
                        Ok(Channel {
                            precision: pclr.precisions[column],
                            samples: samples
                                .iter()
                                .map(|&v| {
                                    pclr.values[usize::from(v).min(entries - 1) * columns + column]
                                })
                                .collect(),
                        })
                    })
                    .collect::<Result<_>>()?
            }
            _ => (0..self.planes.len())
                .map(|c| {
                    self.full(c)
                        .map(|(precision, samples)| Channel { precision, samples })
                })
                .collect::<Result<_>>()?,
        };
        let (mut colours, opacity) = match &self.definitions {
            None => (channels, None),
            Some(defs) => {
                let mut colours: Vec<(u16, usize)> = defs
                    .iter()
                    .filter(|&&(_, kind, asoc)| kind == 0 && asoc != 0 && asoc != u16::MAX)
                    .map(|&(c, _, asoc)| (asoc, usize::from(c)))
                    .collect();
                colours.sort_unstable();
                let opacity = defs
                    .iter()
                    .find(|&&(_, kind, asoc)| (kind == 1 || kind == 2) && asoc == 0)
                    .map(|&(c, _, _)| usize::from(c));
                if colours.is_empty() {
                    colours = defs
                        .iter()
                        .filter(|&&(_, kind, _)| kind == 0)
                        .map(|&(c, _, _)| (0, usize::from(c)))
                        .collect();
                }
                if colours
                    .iter()
                    .map(|&(_, c)| c)
                    .chain(opacity)
                    .any(|c| c >= channels.len())
                {
                    return Err(corrupt("cdef"));
                }
                let opacity = opacity.map(|c| channels[c].clone());
                (
                    colours
                        .iter()
                        .map(|&(_, c)| std::mem::take(&mut channels[c]))
                        .collect(),
                    opacity,
                )
            }
        };
        let colour = if header { self.colour } else { None };
        if colour == Some(Colour::Sycc) && colours.len() >= 3 {
            sycc_to_rgb(&mut colours[..3]);
        }
        Ok(Channels {
            colours,
            opacity,
            colour,
        })
    }
}

impl Default for Channel {
    fn default() -> Channel {
        Channel {
            precision: 1,
            samples: Vec::new(),
        }
    }
}

/// sYCC to sRGB at the precision of Y (IEC 61966-2-1 Amendment 1), the
/// chroma centered on `2^(p − 1)`, in Q16.
fn sycc_to_rgb(c: &mut [Channel]) {
    let p = c[0].precision;
    let top = (1i64 << p) - 1;
    let centre = |ch: &Channel| 1i64 << (ch.precision - 1);
    let (cb0, cr0) = (centre(&c[1]), centre(&c[2]));
    let m = |k: i64, v: i64| (k * v + (1 << 15)) >> 16;
    let n = c[0]
        .samples
        .len()
        .min(c[1].samples.len())
        .min(c[2].samples.len());
    (0..n).for_each(|i| {
        let y = i64::from(c[0].samples[i]);
        let cb = i64::from(c[1].samples[i]) - cb0;
        let cr = i64::from(c[2].samples[i]) - cr0;
        let r = y + m(91_881, cr);
        let g = y - m(22_553, cb) - m(46_802, cr);
        let b = y + m(116_130, cb);
        c[0].samples[i] = r.clamp(0, top) as u16;
        c[1].samples[i] = g.clamp(0, top) as u16;
        c[2].samples[i] = b.clamp(0, top) as u16;
    });
    c[1].precision = p;
    c[2].precision = p;
}
