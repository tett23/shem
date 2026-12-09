//! Simple TrueType character mapping (ISO 32000-1 9.6.6.4, ADRs 0047–0049).

use std::collections::BTreeMap;

use super::simple_encoding::{POST_STANDARD_NAMES, mac_os_code, unicode};
use super::{Tables, bad, u16_at, u32_at};
use crate::error::{Error, Result};

pub(super) fn gids(
    tables: &Tables<'_>,
    glyph_count: usize,
    names: &[&[u8]; 256],
) -> Result<[u16; 256]> {
    let (cmap, to_code) = selected_cmap(tables.required(b"cmap")?)?;
    let mut gids = [0; 256];
    let mut fallback = None;
    for (&name, gid) in names.iter().zip(&mut gids) {
        if matches!(name, b"" | b".notdef") {
            continue;
        }
        *gid = std::str::from_utf8(name)
            .ok()
            .and_then(to_code)
            .map_or(0, |code| cmap.gid(code));
        if *gid == 0 {
            if fallback.is_none() {
                fallback = Some(post_names(tables.get(b"post")?, glyph_count)?);
            }
            *gid = fallback.as_ref().unwrap().get_or_zero(name);
        }
    }
    // The outline cache checks the glyph ID when the character is used.
    Ok(gids)
}

/// The glyph IDs of the names of a substitute: by the Adobe Glyph List and
/// the `(3, 1)` subtable, 0 for a name without one (docs/adr/0067).
pub(super) fn substitute_gids(tables: &Tables<'_>, names: &[&[u8]; 256]) -> Result<[u16; 256]> {
    let cmap = CmapDirectory::read(tables.required(b"cmap")?)?
        .get(3, 1)?
        .ok_or_else(|| Error::new("a substitute without a (3,1) cmap"))?;
    Ok(names.map(|name| {
        std::str::from_utf8(name)
            .ok()
            .and_then(unicode)
            .map_or(0, |code| cmap.gid(code))
    }))
}

/// The Unicode `cmap` of a font: its format 12 subtable `(3, 10)`, or its
/// subtable `(3, 1)` (docs/adr/0067).
pub(crate) struct UnicodeMap<'a>(Cmap<'a>);

impl<'a> UnicodeMap<'a> {
    pub(crate) fn read(tables: &Tables<'a>) -> Result<Self> {
        let directory = CmapDirectory::read(tables.required(b"cmap")?)?;
        if let Some(full) = directory
            .get(3, 10)?
            .filter(|cmap| matches!(cmap, Cmap::Groups(_)))
        {
            return Ok(Self(full));
        }
        directory
            .get(3, 1)?
            .map(Self)
            .ok_or_else(|| Error::new("a font without a Unicode cmap"))
    }

    /// The glyph of a Unicode value, or 0.
    pub(crate) fn gid(&self, code: u32) -> u16 {
        self.0.gid32(code)
    }

    /// The Unicode `cmap` of a system font: the first subtable of
    /// `(3, 10)`, `(3, 1)`, `(0, 4)` and `(0, 3)` that is present and read
    /// (docs/adr/0078).
    pub(crate) fn read_system(table: &'a [u8]) -> Option<Self> {
        let directory = CmapDirectory::read(table).ok()?;
        [(3, 10), (3, 1), (0, 4), (0, 3)]
            .iter()
            .find_map(|&(platform, encoding)| directory.get(platform, encoding).ok().flatten())
            .map(Self)
    }

    /// The ranges of the Unicode values that have a glyph, in increasing
    /// order, each range inclusive and apart from the next.
    pub(crate) fn ranges(&self) -> Vec<(u32, u32)> {
        let field = |group: &[u8; 12], at: usize| {
            u32::from_be_bytes([group[at], group[at + 1], group[at + 2], group[at + 3]])
        };
        let ranges: Vec<(u32, u32)> = match &self.0 {
            Cmap::Groups(groups) => groups
                .as_chunks::<12>()
                .0
                .iter()
                .filter_map(|group| {
                    let (start, end, first) = (field(group, 0), field(group, 4), field(group, 8));
                    // The glyphs past 65535 are none, as are those of a
                    // group from glyph 0 at its start.
                    let end = end.min(start.checked_add(0xffff_u32.checked_sub(first)?)?);
                    let start = if first == 0 {
                        start.checked_add(1)?
                    } else {
                        start
                    };
                    (start <= end).then_some((start, end))
                })
                .collect(),
            cmap => (0..=u16::MAX)
                .filter(|&code| cmap.gid(code) != 0)
                .map(|code| (u32::from(code), u32::from(code)))
                .collect(),
        };
        ranges
            .into_iter()
            .fold(Vec::new(), |mut merged, (start, end)| {
                match merged.last_mut() {
                    Some(last) if last.1.checked_add(1) == Some(start) => last.1 = end,
                    _ => merged.push((start, end)),
                }
                merged
            })
    }
}

/// The glyph of each code by the `(1, 0)` subtable, 0 without it
/// (docs/adr/0078).
pub(crate) fn mac_gids(tables: &Tables<'_>) -> Result<[u16; 256]> {
    let directory = CmapDirectory::read(tables.required(b"cmap")?)?;
    Ok(match directory.get(1, 0)? {
        Some(cmap) => std::array::from_fn(|code| cmap.gid(code as u16)),
        None => [0; 256],
    })
}

/// The glyph of each name by the names of a `post` of format 2, 0 for a
/// name without one or a `post` of another format (docs/adr/0078).
pub(crate) fn post_gids(
    tables: &Tables<'_>,
    glyph_count: usize,
    names: &[&[u8]; 256],
) -> Result<[u16; 256]> {
    let post = match tables.get(b"post")? {
        Some(data) if data.len() >= 32 && u32_at(data, 0)? == 0x0002_0000 => {
            read_custom_post(data, glyph_count)?
        }
        _ => Post::NoNames,
    };
    Ok(names.map(|name| match name {
        b"" | b".notdef" => 0,
        name => post.get_or_zero(name),
    }))
}

pub(super) fn direct_gids(tables: &Tables<'_>) -> Result<[u16; 256]> {
    let directory = CmapDirectory::read(tables.required(b"cmap")?)?;
    let (cmap, base) = if let Some(windows) = directory.get(3, 0)? {
        let base = windows.symbol_base()?;
        (windows, base)
    } else if let Some(macintosh) = directory.get(1, 0)? {
        (macintosh, 0)
    } else {
        return Err(Error::new(
            "unsupported direct TrueType cmap: expected (3,0) or (1,0)",
        ));
    };
    Ok(std::array::from_fn(|byte| cmap.gid(base | byte as u16)))
}

type ToCode = fn(&str) -> Option<u16>;

fn selected_cmap(table: &[u8]) -> Result<(Cmap<'_>, ToCode)> {
    let directory = CmapDirectory::read(table)?;
    if let Some(microsoft) = directory.get(3, 1)? {
        return Ok((microsoft, unicode));
    }
    if let Some(macintosh) = directory.get(1, 0)? {
        return Ok((macintosh, mac_os_code));
    }
    Err(Error::new(
        "unsupported simple TrueType cmap: expected (3,1) or (1,0)",
    ))
}

struct CmapDirectory<'a> {
    table: &'a [u8],
    records: &'a [[u8; 8]],
}

impl<'a> CmapDirectory<'a> {
    fn read(table: &'a [u8]) -> Result<Self> {
        if u16_at(table, 0)? != 0 {
            return Err(bad("cmap version"));
        }
        let num_records = usize::from(u16_at(table, 2)?);
        let directory = table
            .get(4..4 + num_records * 8)
            .ok_or_else(|| bad("truncated cmap directory"))?;
        Ok(Self {
            table,
            records: directory.as_chunks::<8>().0,
        })
    }

    fn get(&self, platform: u16, encoding: u16) -> Result<Option<Cmap<'a>>> {
        let Some(record) = self.records.iter().find(|record| {
            record[..2] == platform.to_be_bytes() && record[2..4] == encoding.to_be_bytes()
        }) else {
            return Ok(None);
        };
        let offset = u32_at(record, 4)? as usize;
        let tail = self
            .table
            .get(offset..)
            .filter(|_| offset >= 4 + self.records.len() * 8)
            .ok_or_else(|| bad("cmap subtable offset"))?;
        Ok(Some(Cmap::read(tail)?))
    }
}

enum Cmap<'a> {
    Bytes(&'a [u8]),
    Trimmed {
        first: u16,
        glyphs: &'a [u8],
    },
    Segments(Vec<CmapSegment<'a>>),
    /// The groups of format 12, 12 bytes each (docs/adr/0067).
    Groups(&'a [u8]),
}

struct CmapSegment<'a> {
    start: u16,
    end: u16,
    delta: u16,
    glyphs: Option<&'a [u8]>,
}

impl<'a> Cmap<'a> {
    fn read(tail: &'a [u8]) -> Result<Self> {
        let format = u16_at(tail, 0)?;
        if format == 12 {
            return Self::read_groups(tail);
        }
        if !matches!(format, 0 | 4 | 6) {
            return Err(Error::new(format!(
                "unsupported TrueType cmap format {format}"
            )));
        }
        let length = usize::from(u16_at(tail, 2)?);
        let table = tail
            .get(..length)
            .ok_or_else(|| bad("truncated cmap subtable"))?;
        match format {
            0 if table.len() == 262 => Ok(Self::Bytes(&table[6..])),
            0 => Err(bad("cmap format 0 length")),
            4 => Ok(Self::Segments(read_segments(table)?)),
            _ => {
                let first = u16_at(table, 6)?;
                let count = usize::from(u16_at(table, 8)?);
                if table.len() != 10 + count * 2 || usize::from(first) + count > 0x1_0000 {
                    return Err(bad("invalid cmap format 6 range"));
                }
                Ok(Self::Trimmed {
                    first,
                    glyphs: &table[10..],
                })
            }
        }
    }

    /// Format 12: the groups, in increasing order of their codes.
    fn read_groups(tail: &'a [u8]) -> Result<Self> {
        let length = u32_at(tail, 4)? as usize;
        let table = tail
            .get(..length)
            .ok_or_else(|| bad("truncated cmap subtable"))?;
        let count = u32_at(table, 12)? as usize;
        let groups = table
            .get(16..)
            .and_then(|groups| groups.get(..count.checked_mul(12)?))
            .ok_or_else(|| bad("truncated cmap format 12 groups"))?;
        let ranges: Vec<(u32, u32)> = groups
            .as_chunks::<12>()
            .0
            .iter()
            .map(|group| Ok((u32_at(group, 0)?, u32_at(group, 4)?)))
            .collect::<Result<_>>()?;
        if ranges.iter().any(|&(start, end)| start > end)
            || ranges.windows(2).any(|w| w[0].1 >= w[1].0)
        {
            return Err(bad("invalid cmap format 12 group order"));
        }
        Ok(Self::Groups(groups))
    }

    /// The glyph of a code of any width; a subtable of 16-bit codes has
    /// no glyph past U+FFFF.
    fn gid32(&self, code: u32) -> u16 {
        match self {
            Self::Groups(groups) => {
                let groups = groups.as_chunks::<12>().0;
                let field = |group: &[u8; 12], at: usize| {
                    u32::from_be_bytes([group[at], group[at + 1], group[at + 2], group[at + 3]])
                };
                let index = groups.partition_point(|group| field(group, 4) < code);
                groups
                    .get(index)
                    .filter(|group| field(group, 0) <= code)
                    .and_then(|group| {
                        u16::try_from(field(group, 8).checked_add(code - field(group, 0))?).ok()
                    })
                    .unwrap_or(0)
            }
            _ => u16::try_from(code).map_or(0, |code| self.gid(code)),
        }
    }

    fn gid(&self, code: u16) -> u16 {
        match self {
            Self::Groups(_) => self.gid32(u32::from(code)),
            Self::Bytes(glyphs) => glyphs
                .get(usize::from(code))
                .map_or(0, |&gid| u16::from(gid)),
            Self::Trimmed { first, glyphs } => code
                .checked_sub(*first)
                .and_then(|index| glyphs.get(usize::from(index) * 2..usize::from(index) * 2 + 2))
                .map_or(0, |pair| u16::from_be_bytes([pair[0], pair[1]])),
            Self::Segments(segments) => {
                let index = segments.partition_point(|segment| segment.end < code);
                let Some(segment) = segments.get(index).filter(|segment| code >= segment.start)
                else {
                    return 0;
                };
                match segment.glyphs {
                    None => code.wrapping_add(segment.delta),
                    Some(glyphs) => {
                        let i = usize::from(code - segment.start) * 2;
                        let gid = u16::from_be_bytes([glyphs[i], glyphs[i + 1]]);
                        if gid == 0 {
                            0
                        } else {
                            gid.wrapping_add(segment.delta)
                        }
                    }
                }
            }
        }
    }

    fn symbol_base(&self) -> Result<u16> {
        let (start, len, segments): (u16, usize, &[CmapSegment<'_>]) = match self {
            Self::Bytes(_) | Self::Groups(_) => return Ok(0),
            Self::Trimmed { first, glyphs } => (*first, glyphs.len() / 2, &[]),
            Self::Segments(segments) => (0, 0, segments),
        };
        // Only nonzero mappings establish the window, regardless of subtable
        // spans that include zero entries or the format 4 terminator.
        let mut bases = (0..len)
            .map(|i| start + i as u16)
            .chain(
                segments
                    .iter()
                    .flat_map(|segment| segment.start..=segment.end),
            )
            .filter(|&code| self.gid(code) != 0)
            .map(|code| code & 0xff00);
        let base = bases.next().unwrap_or(0);
        if matches!(base, 0 | 0xf000 | 0xf100 | 0xf200) && bases.all(|other| other == base) {
            return Ok(base);
        }
        Err(bad("invalid Windows Symbol cmap range"))
    }
}

fn read_segments(data: &[u8]) -> Result<Vec<CmapSegment<'_>>> {
    let twice_count = usize::from(u16_at(data, 6)?);
    let end_codes = 14;
    let pad = end_codes + twice_count;
    let start_codes = pad + 2;
    let deltas = start_codes + twice_count;
    let range_offsets = deltas + twice_count;
    let array_start = range_offsets + twice_count;
    if twice_count == 0
        || !twice_count.is_multiple_of(2)
        || data.len() < array_start
        || !data.len().is_multiple_of(2)
        || u16_at(data, pad)? != 0
    {
        return Err(bad("invalid cmap format 4 layout"));
    }
    let mut segments: Vec<CmapSegment<'_>> = Vec::new();
    for i in (0..twice_count).step_by(2) {
        let start = u16_at(data, start_codes + i)?;
        let end = u16_at(data, end_codes + i)?;
        if start > end || segments.last().is_some_and(|prev| prev.end >= start) {
            return Err(bad("invalid cmap format 4 segment order"));
        }
        let delta = u16_at(data, deltas + i)?;
        let at = range_offsets + i;
        let offset = usize::from(u16_at(data, at)?);
        let glyphs = if offset == 0 {
            None
        } else {
            let first = at + offset;
            let count = usize::from(end - start) + 1;
            if first < array_start || !first.is_multiple_of(2) {
                return Err(bad("cmap format 4 glyph array offset"));
            }
            Some(
                data.get(first..first + count * 2)
                    .ok_or_else(|| bad("truncated cmap format 4 glyph array"))?,
            )
        };
        segments.push(CmapSegment {
            start,
            end,
            delta,
            glyphs,
        });
    }
    if !segments
        .last()
        .is_some_and(|segment| segment.start == u16::MAX)
    {
        return Err(bad("missing cmap format 4 terminal segment"));
    }
    Ok(segments)
}

enum Post<'a> {
    NoNames,
    MacNames,
    Named(BTreeMap<&'a [u8], u16>),
}

impl Post<'_> {
    fn get_or_zero(&self, name: &[u8]) -> u16 {
        match self {
            Self::NoNames => 0,
            Self::MacNames => POST_STANDARD_NAMES
                .iter()
                .position(|standard| standard.as_bytes() == name)
                .unwrap_or(0) as u16,
            Self::Named(names) => names.get(name).copied().unwrap_or(0),
        }
    }
}

fn post_names(data: Option<&[u8]>, glyph_count: usize) -> Result<Post<'_>> {
    let Some(data) = data else {
        return Ok(Post::NoNames);
    };
    if data.len() < 32 {
        return Err(bad("truncated post table"));
    }
    match u32_at(data, 0)? {
        0x0001_0000 if glyph_count == POST_STANDARD_NAMES.len() => Ok(Post::MacNames),
        0x0001_0000 => Err(bad("post format 1 glyph count")),
        0x0002_0000 => read_custom_post(data, glyph_count),
        0x0003_0000 => Ok(Post::NoNames),
        version => Err(Error::new(format!(
            "unsupported TrueType post format {version:08x}"
        ))),
    }
}

fn read_custom_post(data: &[u8], glyph_count: usize) -> Result<Post<'_>> {
    if usize::from(u16_at(data, 32)?) != glyph_count {
        return Err(bad("post format 2 glyph count"));
    }
    let index_end = 34 + 2 * glyph_count;
    let indices = data
        .get(34..index_end)
        .ok_or_else(|| bad("truncated post format 2 name indices"))?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&entry| usize::from(u16::from_be_bytes(entry)));
    let largest = indices.clone().max().unwrap_or(0);
    if largest >= 32768 {
        return Err(bad("reserved post format 2 name index"));
    }
    let needed = (largest + 1).saturating_sub(POST_STANDARD_NAMES.len());
    let mut strings = &data[index_end..];
    let mut custom = Vec::new();
    for _ in 0..needed {
        let Some((&length, rest)) = strings.split_first() else {
            return Err(bad("truncated post format 2 glyph name length"));
        };
        let Some((name, rest)) = rest.split_at_checked(usize::from(length)) else {
            return Err(bad("truncated post format 2 glyph name"));
        };
        custom.push(name);
        strings = rest;
    }
    let mut names = BTreeMap::new();
    for (gid, index) in indices.enumerate() {
        let name = if index < POST_STANDARD_NAMES.len() {
            POST_STANDARD_NAMES[index].as_bytes()
        } else {
            custom[index - POST_STANDARD_NAMES.len()]
        };
        names.entry(name).or_insert(gid as u16);
    }
    Ok(Post::Named(names))
}
