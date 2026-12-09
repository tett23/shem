//! The outlines of TrueType fonts: `head`, `maxp`, `loca` and `glyf`
//! (OpenType specification), without hinting (docs/adr/0004).

use super::Segment;
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, div_round};
use std::collections::BTreeSet;
use std::ops::{Deref, Range};
use std::sync::Arc;

mod collection;
mod gsub;
mod simple_encoding;
mod simple_map;
pub(crate) use collection::{collection_directory, is_collection};
pub(crate) use gsub::vertical_substitutes;
pub(crate) use simple_encoding::SimpleEncoding;
pub(crate) use simple_map::{UnicodeMap, mac_gids, post_gids};

fn bad(what: &str) -> Error {
    Error::new(format!("malformed TrueType font: {what}"))
}

fn u8_at(d: &[u8], i: usize) -> Result<u8> {
    d.get(i).copied().ok_or_else(|| bad("unexpected end"))
}

fn u16_at(d: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from(u8_at(d, i)?) << 8 | u16::from(u8_at(d, i + 1)?))
}

fn i16_at(d: &[u8], i: usize) -> Result<i16> {
    Ok(u16_at(d, i)? as i16)
}

fn u32_at(d: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from(u16_at(d, i)?) << 16 | u32::from(u16_at(d, i + 2)?))
}

const MAX_DEPTH: usize = 8;
/// An outline reads at most this many glyphs, itself and the components of
/// its composites (docs/adr/0021).
const MAX_GLYPHS: usize = 256;

/// The bytes of a font program: decoded from a stream and shared by the
/// fonts of the stream (docs/adr/0057), or bundled in the binary
/// (docs/adr/0067).
#[derive(Clone)]
pub(crate) enum FontBytes {
    Shared(Arc<Vec<u8>>),
    Static(&'static [u8]),
}

impl Deref for FontBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Shared(data) => data,
            Self::Static(data) => data,
        }
    }
}

/// unitsPerEm of the tables of a font (docs/adr/0078).
pub(crate) fn units_per_em(tables: &Tables<'_>) -> Result<u16> {
    match u16_at(tables.required(b"head")?, 18)? {
        0 => Err(bad("unitsPerEm")),
        units => Ok(units),
    }
}

/// The advance width of a glyph in `hmtx` of the tables of a font, in
/// font units (docs/adr/0078).
pub(crate) fn advance(tables: &Tables<'_>, gid: u16) -> Result<u16> {
    let metrics = usize::from(u16_at(tables.required(b"hhea")?, 34)?);
    let last = metrics.checked_sub(1).ok_or_else(|| bad("hhea"))?;
    u16_at(tables.required(b"hmtx")?, 4 * usize::from(gid).min(last))
}

/// Whether the font at `directory` has CFF outlines (`OTTO`).
pub(crate) fn has_cff_outlines(data: &[u8], directory: usize) -> bool {
    data.get(directory..directory + 4) == Some(b"OTTO".as_slice())
}

pub struct TrueType {
    units_per_em: u16,
    /// The offsets of the glyphs in `glyf`, one more than the glyphs.
    loca: Vec<usize>,
    /// The font program, which the fonts of its stream share
    /// (docs/adr/0057).
    data: FontBytes,
    /// Where the table directory of the font is in `data`: 0, or the
    /// offset of a font of a collection (docs/adr/0067).
    directory: usize,
    /// Where the `glyf` table is in `data`.
    glyf: Range<usize>,
}

/// A point of a contour, in font units, and whether it is on the curve.
#[derive(Clone, Copy)]
struct Point {
    x: Fixed,
    y: Fixed,
    on: bool,
}

fn mid(a: Point, b: Point) -> Result<Point> {
    let m = |p: Fixed, q: Fixed| Fixed::from_wide((i128::from(p.raw()) + i128::from(q.raw())) / 2);
    Ok(Point {
        x: m(a.x, b.x)?,
        y: m(a.y, b.y)?,
        on: true,
    })
}

/// The cubic Bézier curve of the quadratic `p0 q p2`, its control points
/// `p0 + 2(q − p0)/3` and `p2 + 2(q − p2)/3` rounded once.
fn cubic(p0: Point, q: Point, p2: Point) -> Result<Segment> {
    let third = |a: Fixed, b: Fixed| {
        Fixed::from_wide(
            i128::from(a.raw()) + div_round(2 * (i128::from(b.raw()) - i128::from(a.raw())), 3),
        )
    };
    Ok(Segment::Curve([
        third(p0.x, q.x)?,
        third(p0.y, q.y)?,
        third(p2.x, q.x)?,
        third(p2.y, q.y)?,
        p2.x,
        p2.y,
    ]))
}

/// The segments of a closed contour of quadratic points.
fn contour(points: &[Point]) -> Result<Vec<Segment>> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let (start, sequence): (Point, Vec<Point>) = match points.iter().position(|p| p.on) {
        Some(s) => (
            points[s],
            points[s + 1..]
                .iter()
                .chain(&points[..s])
                .copied()
                .collect(),
        ),
        None if points.len() == 1 => (
            Point {
                on: true,
                ..points[0]
            },
            Vec::new(),
        ),
        None => (
            mid(points[0], points[1])?,
            points[1..].iter().chain(&points[..1]).copied().collect(),
        ),
    };
    let mut out = vec![Segment::Move(start.x, start.y)];
    let mut current = start;
    let mut control: Option<Point> = None;
    for q in sequence.into_iter().chain(std::iter::once(start)) {
        match (q.on, control) {
            (true, Some(c)) => {
                out.push(cubic(current, c, q)?);
                current = q;
                control = None;
            }
            (true, None) => {
                out.push(Segment::Line(q.x, q.y));
                current = q;
            }
            (false, Some(c)) => {
                let m = mid(c, q)?;
                out.push(cubic(current, c, m)?);
                current = m;
                control = Some(q);
            }
            (false, None) => control = Some(q),
        }
    }
    // The last line back to the start is the closing of the contour.
    if out.last() == Some(&Segment::Line(start.x, start.y)) && out.len() > 1 {
        out.pop();
    }
    out.push(Segment::Close);
    Ok(out)
}

/// An F2Dot14 number as Q32.32.
fn f2dot14(v: i16) -> Fixed {
    Fixed::from_raw(i64::from(v) << 18)
}

fn transform(segments: Vec<Segment>, m: &Matrix) -> Result<Vec<Segment>> {
    let t = |x: Fixed, y: Fixed| m.apply(x, y);
    segments
        .into_iter()
        .map(|s| {
            Ok(match s {
                Segment::Move(x, y) => {
                    let (x, y) = t(x, y)?;
                    Segment::Move(x, y)
                }
                Segment::Line(x, y) => {
                    let (x, y) = t(x, y)?;
                    Segment::Line(x, y)
                }
                Segment::Curve(c) => {
                    let (x1, y1) = t(c[0], c[1])?;
                    let (x2, y2) = t(c[2], c[3])?;
                    let (x3, y3) = t(c[4], c[5])?;
                    Segment::Curve([x1, y1, x2, y2, x3, y3])
                }
                Segment::Close => Segment::Close,
            })
        })
        .collect()
}

pub(crate) struct Tables<'a> {
    data: &'a [u8],
    entries: &'a [u8],
    malformed: fn(&str) -> Error,
}

impl<'a> Tables<'a> {
    /// The tables of the TrueType font whose directory is at `directory`.
    fn read(data: &'a [u8], directory: usize) -> Result<Self> {
        match data.get(directory..directory + 4) {
            Some([0, 1, 0, 0]) | Some(b"true") => {}
            _ => return Err(bad("sfnt version")),
        }
        Self::read_directory(data, directory, bad)
    }

    /// The tables of a font with TrueType or CFF outlines (docs/adr/0067).
    pub(crate) fn read_any(data: &'a [u8], directory: usize) -> Result<Self> {
        match data.get(directory..directory + 4) {
            Some([0, 1, 0, 0]) | Some(b"true") | Some(b"OTTO") => {}
            _ => return Err(bad("sfnt version")),
        }
        Self::read_directory(data, directory, bad)
    }

    fn read_directory(
        data: &'a [u8],
        directory: usize,
        malformed: fn(&str) -> Error,
    ) -> Result<Self> {
        let count = u16_at(data, directory + 4).map_err(|_| malformed("unexpected end"))?;
        let start = directory + 12;
        let end = start + usize::from(count) * 16;
        let entries = data
            .get(start..end)
            .ok_or_else(|| malformed("table directory past the end"))?;
        Ok(Self {
            data,
            entries,
            malformed,
        })
    }

    fn read_opentype(data: &'a [u8], version: &[u8; 4]) -> Result<Self> {
        fn malformed(what: &str) -> Error {
            Error::new(format!("malformed OpenType font: {what}"))
        }
        if data.first_chunk() != Some(version) {
            return Err(malformed("sfnt version"));
        }
        let tables = Self::read_directory(data, 0, malformed)?;
        let mut tags = BTreeSet::new();
        for entry in tables.entries.as_chunks::<16>().0 {
            let tag = &entry[..4];
            if !tags.insert(tag) {
                return Err(malformed(&format!(
                    "duplicate {:?} table",
                    String::from_utf8_lossy(tag)
                )));
            }
            tables.entry_data(entry)?;
        }
        // A variable font is drawn at its default instance: `fvar`,
        // `gvar` and `HVAR` are not read (docs/adr/0067).
        Ok(tables)
    }

    fn entry_data(&self, entry: &[u8; 16]) -> Result<&'a [u8]> {
        self.entry_range(entry).map(|range| &self.data[range])
    }

    /// Where the table of an entry is in the font program.
    fn entry_range(&self, entry: &[u8; 16]) -> Result<Range<usize>> {
        let offset = u32_at(entry, 8)? as usize;
        let length = u32_at(entry, 12)? as usize;
        self.data
            .get(offset..)
            .and_then(|tail| tail.get(..length))
            .map(|_| offset..offset + length)
            .ok_or_else(|| (self.malformed)("table past the end"))
    }

    pub(crate) fn get(&self, tag: &[u8; 4]) -> Result<Option<&'a [u8]>> {
        Ok(self.range(tag)?.map(|range| &self.data[range]))
    }

    /// Where a table is in the font program.
    fn range(&self, tag: &[u8; 4]) -> Result<Option<Range<usize>>> {
        self.entries
            .as_chunks::<16>()
            .0
            .iter()
            .find(|entry| &entry[..4] == tag)
            .map(|entry| self.entry_range(entry))
            .transpose()
    }

    pub(crate) fn required(&self, tag: &[u8; 4]) -> Result<&'a [u8]> {
        self.required_range(tag).map(|range| &self.data[range])
    }

    fn required_range(&self, tag: &[u8; 4]) -> Result<Range<usize>> {
        self.range(tag)?
            .ok_or_else(|| (self.malformed)(&format!("no {} table", String::from_utf8_lossy(tag))))
    }
}

pub(super) fn opentype_truetype(data: &[u8], simple: bool) -> Result<()> {
    let tables = Tables::read_opentype(data, b"\0\x01\0\0")?;
    for tag in [b"head", b"hhea", b"hmtx", b"maxp", b"loca", b"glyf"] {
        tables.required(tag)?;
    }
    if simple {
        tables.required(b"cmap")?;
    }
    Ok(())
}

/// The CFF outlines of an OpenType font: its `CFF ` table, or its `CFF2`
/// table and `true` (docs/adr/0067).
pub(super) fn opentype_cff(data: &[u8]) -> Result<(&[u8], bool)> {
    let tables = Tables::read_opentype(data, b"OTTO")?;
    tables.required(b"cmap")?;
    cff_table(&tables)
}

/// The CFF outlines of the font at `directory` of a program with CFF
/// outlines, as [`opentype_cff`] (docs/adr/0067).
pub(crate) fn sfnt_cff(data: &[u8], directory: usize) -> Result<(&[u8], bool)> {
    cff_table(&Tables::read_any(data, directory)?)
}

fn cff_table<'a>(tables: &Tables<'a>) -> Result<(&'a [u8], bool)> {
    match tables.get(b"CFF ")? {
        Some(cff) => Ok((cff, false)),
        None => tables.required(b"CFF2").map(|cff2| (cff2, true)),
    }
}

/// The glyph IDs of the codes of a simple font with CFF outlines in an
/// sfnt (docs/adr/0067): by the names of its encoding, or, without one,
/// directly.
pub(crate) fn sfnt_simple_gids(
    data: &[u8],
    directory: usize,
    glyph_count: usize,
    names: Option<&[&[u8]; 256]>,
) -> Result<[u16; 256]> {
    let tables = Tables::read_any(data, directory)?;
    match names {
        Some(names) => simple_map::gids(&tables, glyph_count, names),
        None => simple_map::direct_gids(&tables),
    }
}

impl TrueType {
    #[cfg(test)]
    pub(crate) fn parse_simple_with_names(
        data: &[u8],
        names: &[&[u8]; 256],
    ) -> Result<(Self, [u16; 256])> {
        let font = Self::parse(data)?;
        let gids = font.simple_gids_with_names(names)?;
        Ok((font, gids))
    }

    #[cfg(test)]
    pub(crate) fn parse_simple_direct(data: &[u8]) -> Result<(Self, [u16; 256])> {
        let font = Self::parse(data)?;
        let gids = font.direct_gids()?;
        Ok((font, gids))
    }

    #[cfg(test)]
    pub(crate) fn parse_simple(
        data: &[u8],
        encoding: SimpleEncoding,
    ) -> Result<(Self, [u16; 256])> {
        let font = Self::parse(data)?;
        let gids = font.simple_gids(encoding)?;
        Ok((font, gids))
    }

    /// The glyph IDs of the codes of a simple font by the names of its
    /// encoding. The font itself is the same for every encoding, so the
    /// simple fonts of one stream share it (docs/adr/0057).
    pub(crate) fn simple_gids_with_names(&self, names: &[&[u8]; 256]) -> Result<[u16; 256]> {
        simple_map::gids(&self.tables()?, self.glyph_count(), names)
    }

    /// The glyph IDs of the codes of a symbolic simple font.
    pub(crate) fn direct_gids(&self) -> Result<[u16; 256]> {
        simple_map::direct_gids(&self.tables()?)
    }

    /// The glyph IDs of the names of a substitute, by the Adobe Glyph List
    /// and the Unicode `cmap`; 0 for a name without a glyph
    /// (docs/adr/0067).
    pub(crate) fn substitute_gids(&self, names: &[&[u8]; 256]) -> Result<[u16; 256]> {
        simple_map::substitute_gids(&self.tables()?, names)
    }

    /// The advance width of a glyph in `hmtx`, in font units.
    pub(crate) fn advance(&self, gid: u16) -> Result<u16> {
        advance(&self.tables()?, gid)
    }

    fn tables(&self) -> Result<Tables<'_>> {
        Tables::read(&self.data, self.directory)
    }

    /// The glyph IDs of the codes of a simple font with a named encoding.
    pub(crate) fn simple_gids(&self, encoding: SimpleEncoding) -> Result<[u16; 256]> {
        let names = std::array::from_fn(|code| encoding.glyph_name(code as u8).as_bytes());
        self.simple_gids_with_names(&names)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::parse_shared(Arc::new(data.to_vec()))
    }

    /// Reads a font program without copying it: the font keeps `data`.
    pub(crate) fn parse_shared(data: Arc<Vec<u8>>) -> Result<Self> {
        Self::parse_at(FontBytes::Shared(data), 0)
    }

    /// Reads the font whose table directory is at `directory`, without
    /// copying the program (docs/adr/0067).
    pub(crate) fn parse_at(data: FontBytes, directory: usize) -> Result<Self> {
        let (units_per_em, loca, glyf) = Self::parse_outlines(&Tables::read(&data, directory)?)?;
        Ok(TrueType {
            units_per_em,
            loca,
            data,
            directory,
            glyf,
        })
    }

    /// unitsPerEm, the offsets of the glyphs and the place of `glyf`.
    fn parse_outlines(tables: &Tables<'_>) -> Result<(u16, Vec<usize>, Range<usize>)> {
        let head = tables.required(b"head")?;
        let units_per_em = u16_at(head, 18)?;
        if units_per_em == 0 {
            return Err(bad("unitsPerEm"));
        }
        let long = match i16_at(head, 50)? {
            0 => false,
            1 => true,
            _ => return Err(bad("indexToLocFormat")),
        };
        let glyphs = usize::from(u16_at(tables.required(b"maxp")?, 4)?);
        let loca_table = tables.required(b"loca")?;
        let loca = (0..=glyphs)
            .map(|i| {
                if long {
                    u32_at(loca_table, i * 4).map(|v| v as usize)
                } else {
                    u16_at(loca_table, i * 2).map(|v| usize::from(v) * 2)
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let glyf = tables.required_range(b"glyf")?;
        if loca.windows(2).any(|w| w[0] > w[1]) || loca.last().is_some_and(|&e| e > glyf.len()) {
            return Err(bad("loca"));
        }
        Ok((units_per_em, loca, glyf))
    }

    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    pub fn glyph_count(&self) -> usize {
        self.loca.len() - 1
    }

    /// The outline of a glyph, in font units.
    pub fn outline(&self, gid: u16) -> Result<Vec<Segment>> {
        self.glyph(gid, 0, &mut 0)
    }

    /// The outline of a glyph `depth` composites down, counting it in
    /// `read`, the glyphs read for the outline so far.
    fn glyph(&self, gid: u16, depth: usize, read: &mut usize) -> Result<Vec<Segment>> {
        if depth > MAX_DEPTH {
            return Err(Error::new("composite glyphs nested too deep"));
        }
        *read += 1;
        if *read > MAX_GLYPHS {
            return Err(Error::new(format!(
                "composite glyph of more than {MAX_GLYPHS} glyphs"
            )));
        }
        let g = usize::from(gid);
        if g >= self.glyph_count() {
            return Err(Error::new(format!("glyph {gid} is not in the font")));
        }
        let data = &self.data[self.glyf.clone()][self.loca[g]..self.loca[g + 1]];
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let contours = i16_at(data, 0)?;
        if contours >= 0 {
            simple(data, contours as usize)
        } else {
            self.composite(data, depth, read)
        }
    }

    fn composite(&self, data: &[u8], depth: usize, read: &mut usize) -> Result<Vec<Segment>> {
        let mut out = Vec::new();
        let mut i = 10;
        loop {
            let flags = u16_at(data, i)?;
            let component = u16_at(data, i + 2)?;
            i += 4;
            if flags & 0x0002 == 0 {
                return Err(Error::new(
                    "unsupported composite glyph that matches points",
                ));
            }
            let (dx, dy) = if flags & 0x0001 != 0 {
                let v = (i16_at(data, i)?, i16_at(data, i + 2)?);
                i += 4;
                (i64::from(v.0), i64::from(v.1))
            } else {
                let v = (u8_at(data, i)? as i8, u8_at(data, i + 1)? as i8);
                i += 2;
                (i64::from(v.0), i64::from(v.1))
            };
            let (a, b, c, d) = if flags & 0x0008 != 0 {
                let s = f2dot14(i16_at(data, i)?);
                i += 2;
                (s, Fixed::ZERO, Fixed::ZERO, s)
            } else if flags & 0x0040 != 0 {
                let (sx, sy) = (f2dot14(i16_at(data, i)?), f2dot14(i16_at(data, i + 2)?));
                i += 4;
                (sx, Fixed::ZERO, Fixed::ZERO, sy)
            } else if flags & 0x0080 != 0 {
                let v = (0..4)
                    .map(|k| i16_at(data, i + 2 * k).map(f2dot14))
                    .collect::<Result<Vec<_>>>()?;
                i += 8;
                (v[0], v[1], v[2], v[3])
            } else {
                (Fixed::ONE, Fixed::ZERO, Fixed::ZERO, Fixed::ONE)
            };
            // x' = xscale x + scale10 y + dx, y' = scale01 x + yscale y + dy;
            // SCALED_COMPONENT_OFFSET transforms the offset too
            // (docs/adr/0067).
            let (dx, dy) = (Fixed::from_int(dx)?, Fixed::from_int(dy)?);
            let (dx, dy) = if flags & 0x0800 != 0 {
                Matrix::new([a, b, c, d, Fixed::ZERO, Fixed::ZERO]).apply(dx, dy)?
            } else {
                (dx, dy)
            };
            let m = Matrix::new([a, b, c, d, dx, dy]);
            out.extend(transform(self.glyph(component, depth + 1, read)?, &m)?);
            if flags & 0x0020 == 0 {
                return Ok(out);
            }
        }
    }
}

/// The outline of a simple glyph.
fn simple(data: &[u8], contours: usize) -> Result<Vec<Segment>> {
    let ends = (0..contours)
        .map(|k| u16_at(data, 10 + 2 * k).map(usize::from))
        .collect::<Result<Vec<_>>>()?;
    if ends.windows(2).any(|w| w[0] >= w[1]) {
        return Err(bad("contour end points"));
    }
    let count = ends.last().map_or(0, |&e| e + 1);
    let instructions = usize::from(u16_at(data, 10 + 2 * contours)?);
    let mut i = 12 + 2 * contours + instructions;
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let f = u8_at(data, i)?;
        i += 1;
        let repeat = if f & 0x08 != 0 {
            i += 1;
            usize::from(u8_at(data, i - 1)?)
        } else {
            0
        };
        flags.extend(std::iter::repeat_n(f, repeat + 1));
    }
    flags.truncate(count);
    let mut coordinates = |short: u8, same: u8| -> Result<Vec<i64>> {
        let mut v = 0i64;
        flags
            .iter()
            .map(|&f| {
                let delta = if f & short != 0 {
                    let b = i64::from(u8_at(data, i)?);
                    i += 1;
                    if f & same != 0 { b } else { -b }
                } else if f & same != 0 {
                    0
                } else {
                    let d = i64::from(i16_at(data, i)?);
                    i += 2;
                    d
                };
                v += delta;
                Ok(v)
            })
            .collect()
    };
    let xs = coordinates(0x02, 0x10)?;
    let ys = coordinates(0x04, 0x20)?;
    let points = flags
        .iter()
        .zip(xs.iter().zip(&ys))
        .map(|(&f, (&x, &y))| {
            Ok(Point {
                x: Fixed::from_int(x)?,
                y: Fixed::from_int(y)?,
                on: f & 0x01 != 0,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let starts = std::iter::once(0).chain(ends.iter().map(|e| e + 1));
    starts
        .zip(&ends)
        .map(|(s, &e)| contour(&points[s..=e]))
        .collect::<Result<Vec<_>>>()
        .map(|v| v.concat())
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod simple_tests;
