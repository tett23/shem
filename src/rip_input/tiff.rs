//! Independent reader for the Classic TIFF plate format in ADRs 0087 and 0092.

mod comparison;

pub use comparison::{
    ExpectedPlate, Finding, FindingKind, PlateFile, PlateKey, Registration, compare_plates,
};

use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// One bit, WhiteIsZero, most significant bit first.
    Screen1,
    /// BlackIsZero with unsigned 8-bit samples.
    Gray8,
    /// BlackIsZero with unsigned little-endian 16-bit samples.
    Gray16,
}

impl Format {
    pub(super) fn bits(self) -> u16 {
        match self {
            Self::Screen1 => 1,
            Self::Gray8 => 8,
            Self::Gray16 => 16,
        }
    }

    fn max(self) -> u16 {
        match self {
            Self::Screen1 => 1,
            Self::Gray8 => 255,
            Self::Gray16 => 65535,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub format: Format,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

#[derive(Debug)]
pub struct Image<'a> {
    layout: Layout,
    strip: &'a [u8],
    row_bytes: usize,
}

impl Image<'_> {
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Reads a raw sample in left-to-right, top-to-bottom page coordinates.
    pub fn sample(&self, point: Point) -> Option<u16> {
        let index = usize::try_from(point.x).ok()?;
        let row_start = usize::try_from(point.y).ok()?.checked_mul(self.row_bytes)?;
        let row_end = row_start.checked_add(self.row_bytes)?;
        if point.x >= self.layout.width || point.y >= self.layout.height {
            return None;
        }
        let row = self.strip.get(row_start..row_end)?;
        match self.layout.format {
            Format::Screen1 => Some(u16::from((row.get(index / 8)? >> (7 - index % 8)) & 1)),
            Format::Gray8 => Some(u16::from(*row.get(index)?)),
            Format::Gray16 => {
                let at = index.checked_mul(2)?;
                Some(u16::from_le_bytes(
                    row.get(at..at.checked_add(2)?)?.try_into().ok()?,
                ))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    Header,
    OddOffset,
    OutOfBounds,
    TagOrder,
    MissingTag,
    TagValue,
    Layout,
    StripLength,
    Padding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub kind: ReadKind,
    pub tag: Option<u16>,
    pub offset: usize,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TIFF offset {}: {:?}", self.offset, self.kind)?;
        if let Some(tag) = self.tag {
            write!(f, " (tag {tag})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ReadError {}

type Result<T> = std::result::Result<T, ReadError>;

fn error(kind: ReadKind, offset: usize, tag: Option<u16>) -> ReadError {
    ReadError { kind, offset, tag }
}

const WIDTH: u16 = 256;
const HEIGHT: u16 = 257;
const BITS_PER_SAMPLE: u16 = 258;
const COMPRESSION: u16 = 259;
const PHOTOMETRIC: u16 = 262;
const FILL_ORDER: u16 = 266;
const STRIP_OFFSETS: u16 = 273;
const ORIENTATION: u16 = 274;
const SAMPLES_PER_PIXEL: u16 = 277;
const ROWS_PER_STRIP: u16 = 278;
const STRIP_BYTE_COUNTS: u16 = 279;
const X_RESOLUTION: u16 = 282;
const Y_RESOLUTION: u16 = 283;
const PLANAR_CONFIGURATION: u16 = 284;
const RESOLUTION_UNIT: u16 = 296;
const SAMPLE_FORMAT: u16 = 339;

struct Tag<'a> {
    number: u16,
    kind: u16,
    count: u32,
    offset: usize,
    external: Option<(usize, usize)>,
    value: &'a [u8],
}

impl Tag<'_> {
    fn scalar(&self) -> Result<u32> {
        match (self.kind, self.count) {
            (3, 1) => Ok(u32::from(le16(self.value))),
            (4, 1) => Ok(le32(self.value)),
            _ => Err(self.bad(ReadKind::TagValue)),
        }
    }

    fn short(&self) -> Result<u16> {
        if self.kind != 3 || self.count != 1 {
            return Err(self.bad(ReadKind::TagValue));
        }
        Ok(le16(self.value))
    }

    fn dpi(&self) -> Result<u32> {
        if self.kind != 5 || self.count != 1 || le32(&self.value[4..]) != 1 {
            return Err(self.bad(ReadKind::TagValue));
        }
        let dpi = le32(self.value);
        if dpi == 0 {
            return Err(self.bad(ReadKind::TagValue));
        }
        Ok(dpi)
    }

    fn bad(&self, kind: ReadKind) -> ReadError {
        error(kind, self.offset, Some(self.number))
    }
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes[..2].try_into().unwrap())
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn span(data: &[u8], offset: usize, len: usize, tag: Option<u16>) -> Result<&[u8]> {
    let invalid = || error(ReadKind::OutOfBounds, offset, tag);
    data.get(offset..offset.checked_add(len).ok_or_else(invalid)?)
        .ok_or_else(invalid)
}

fn even(offset: usize, tag: Option<u16>) -> Result<()> {
    if !offset.is_multiple_of(2) {
        return Err(error(ReadKind::OddOffset, offset, tag));
    }
    Ok(())
}

fn tag<'a>(data: &'a [u8], entry: &'a [u8], offset: usize, ifd_end: usize) -> Result<Tag<'a>> {
    let number = le16(entry);
    let kind = le16(&entry[2..]);
    let count = le32(&entry[4..]);
    let size = match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => return Err(error(ReadKind::TagValue, offset, Some(number))),
    };
    let bytes = (count as usize)
        .checked_mul(size)
        .filter(|&n| n > 0)
        .ok_or_else(|| error(ReadKind::TagValue, offset, Some(number)))?;
    let (value, external) = if bytes <= 4 {
        (&entry[8..8 + bytes], None)
    } else {
        let at = le32(&entry[8..]) as usize;
        even(at, Some(number))?;
        let value = span(data, at, bytes, Some(number))?;
        if at < ifd_end {
            return Err(error(ReadKind::Layout, at, Some(number)));
        }
        (value, Some((at, at + bytes)))
    };
    Ok(Tag {
        number,
        kind,
        count,
        offset,
        external,
        value,
    })
}

/// Verifies and opens an uncompressed, single-strip, little-endian plate TIFF.
pub fn read(data: &[u8]) -> Result<Image<'_>> {
    let header = data
        .get(..8)
        .ok_or_else(|| error(ReadKind::Header, 0, None))?;
    if &header[..4] != b"II\x2a\x00" {
        return Err(error(ReadKind::Header, 0, None));
    }
    let offset = le32(&header[4..]) as usize;
    even(offset, None)?;
    if offset < 8 {
        return Err(error(ReadKind::Layout, offset, None));
    }
    let count = usize::from(le16(span(data, offset, 2, None)?));
    let entries = span(data, offset + 2, count * 12 + 4, None)?;
    if le32(&entries[count * 12..]) != 0 {
        return Err(error(ReadKind::Layout, offset + 2 + count * 12, None));
    }
    let ifd_end = offset + 2 + entries.len();
    let mut previous = None;
    let mut tags = BTreeMap::new();
    for (index, entry) in entries[..count * 12].as_chunks::<12>().0.iter().enumerate() {
        let at = offset + 2 + index * 12;
        let number = le16(entry);
        if previous.is_some_and(|p| p >= number) {
            return Err(error(ReadKind::TagOrder, at, Some(number)));
        }
        previous = Some(number);
        tags.insert(number, tag(data, entry, at, ifd_end)?);
    }
    let get = |n| {
        tags.get(&n)
            .ok_or_else(|| error(ReadKind::MissingTag, offset, Some(n)))
    };
    let width = get(WIDTH)?.scalar()?;
    let height = get(HEIGHT)?.scalar()?;
    if width == 0 || height == 0 || get(ROWS_PER_STRIP)?.scalar()? != height {
        return Err(error(ReadKind::Layout, offset, Some(ROWS_PER_STRIP)));
    }
    for n in [COMPRESSION, FILL_ORDER, ORIENTATION, SAMPLES_PER_PIXEL] {
        let value = get(n)?;
        if value.short()? != 1 {
            return Err(value.bad(ReadKind::Layout));
        }
    }
    for n in [PLANAR_CONFIGURATION, SAMPLE_FORMAT] {
        if let Some(value) = tags.get(&n)
            && value.short()? != 1
        {
            return Err(value.bad(ReadKind::Layout));
        }
    }
    for n in [271, 272, 306] {
        // Make, Model, DateTime
        if let Some(value) = tags.get(&n) {
            return Err(value.bad(ReadKind::Layout));
        }
    }
    let format = match (get(BITS_PER_SAMPLE)?.short()?, get(PHOTOMETRIC)?.short()?) {
        (1, 0) => Format::Screen1,
        (8, 1) => Format::Gray8,
        (16, 1) => Format::Gray16,
        _ => return Err(get(PHOTOMETRIC)?.bad(ReadKind::Layout)),
    };
    let dpi = get(X_RESOLUTION)?.dpi()?;
    if get(Y_RESOLUTION)?.dpi()? != dpi || get(RESOLUTION_UNIT)?.short()? != 2 {
        return Err(get(Y_RESOLUTION)?.bad(ReadKind::Layout));
    }
    let row_bytes = (u64::from(width) * u64::from(format.bits())).div_ceil(8);
    let length = row_bytes
        .checked_mul(u64::from(height))
        .ok_or_else(|| error(ReadKind::StripLength, offset, Some(STRIP_BYTE_COUNTS)))?;
    if u64::from(get(STRIP_BYTE_COUNTS)?.scalar()?) != length {
        return Err(get(STRIP_BYTE_COUNTS)?.bad(ReadKind::StripLength));
    }
    let length = usize::try_from(length)
        .map_err(|_| error(ReadKind::StripLength, offset, Some(STRIP_BYTE_COUNTS)))?;
    let start = get(STRIP_OFFSETS)?.scalar()? as usize;
    even(start, Some(STRIP_OFFSETS))?;
    let strip = span(data, start, length, Some(STRIP_OFFSETS))?;
    if start < ifd_end
        || tags
            .values()
            .any(|tag| tag.external.is_some_and(|(_, end)| end > start))
    {
        return Err(error(ReadKind::Layout, start, Some(STRIP_OFFSETS)));
    }
    let row_bytes = usize::try_from(row_bytes)
        .map_err(|_| error(ReadKind::StripLength, offset, Some(STRIP_BYTE_COUNTS)))?;
    let tail = width % 8;
    if format == Format::Screen1 && tail != 0 {
        let mask = u8::MAX >> tail;
        for (y, row) in strip.chunks_exact(row_bytes).enumerate() {
            if row[row_bytes - 1] & mask != 0 {
                return Err(error(
                    ReadKind::Padding,
                    start + (y + 1) * row_bytes - 1,
                    None,
                ));
            }
        }
    }
    Ok(Image {
        layout: Layout {
            width,
            height,
            dpi,
            format,
        },
        strip,
        row_bytes,
    })
}
