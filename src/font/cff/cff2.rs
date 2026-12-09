//! The default instance of a CFF2 font (OpenType 1.9, CFF2): its
//! charstrings, subroutines and Font DICTs, and the number of regions of
//! each item variation data, which `blend` needs (docs/adr/0067).

use std::collections::BTreeMap;

use super::{
    Bytes, Cff, Fixed, Keep, Variations, bad, dict_offset, font_matrix, offset_at, parse_dict_with,
    u8_at, u16_at,
};
use crate::error::{Error, Result};

/// The last one-byte DICT operator of CFF2: `vstore`.
const LAST_OPERATOR: u8 = 24;

fn u32_at(d: &[u8], i: usize) -> Result<usize> {
    offset_at(d, i, 4)
}

/// A CFF2 INDEX, whose count is 32 bits: its items.
fn parse_index(data: &[u8], offset: usize) -> Result<Vec<&[u8]>> {
    let count = u32_at(data, offset)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let size = usize::from(u8_at(data, offset + 4)?);
    if !(1..=4).contains(&size) || count > data.len() / size {
        return Err(bad("INDEX offset size"));
    }
    let offsets = (0..=count)
        .map(|i| offset_at(data, offset + 5 + i * size, size))
        .collect::<Result<Vec<_>>>()?;
    let base = offset + 5 + (count + 1) * size - 1;
    if offsets[0] != 1 || offsets.windows(2).any(|w| w[0] > w[1]) {
        return Err(bad("INDEX offsets"));
    }
    if base
        .checked_add(offsets[count])
        .is_none_or(|end| end > data.len())
    {
        return Err(bad("INDEX past the end"));
    }
    Ok(offsets
        .windows(2)
        .map(|w| &data[base + w[0]..base + w[1]])
        .collect())
}

fn parse_dict(data: &[u8]) -> Result<BTreeMap<u16, Vec<Fixed>>> {
    parse_dict_with(data, false, LAST_OPERATOR)
}

/// The Font DICT of each glyph: formats 0, 3 and 4.
fn parse_fd_select(data: &[u8], offset: usize, glyphs: usize) -> Result<Vec<u16>> {
    let ranges = |count: usize, at: usize, wide: bool| -> Result<Vec<u16>> {
        let (first, record) = if wide { (4, 6) } else { (2, 3) };
        let glyph = |at: usize| {
            if wide {
                u32_at(data, at)
            } else {
                u16_at(data, at).map(usize::from)
            }
        };
        let mut out = Vec::with_capacity(glyphs);
        for r in 0..count {
            let at = at + r * record;
            let start = glyph(at)?;
            let fd = if wide {
                u16_at(data, at + first)?
            } else {
                u16::from(u8_at(data, at + first)?)
            };
            let next = glyph(at + record)?;
            if start != out.len() || next < start || next > glyphs {
                return Err(bad("FDSelect ranges"));
            }
            out.extend(std::iter::repeat_n(fd, next - start));
        }
        if out.len() != glyphs {
            return Err(bad("FDSelect does not cover the glyphs"));
        }
        Ok(out)
    };
    match u8_at(data, offset)? {
        0 => (0..glyphs)
            .map(|g| u8_at(data, offset + 1 + g).map(u16::from))
            .collect(),
        3 => ranges(usize::from(u16_at(data, offset + 1)?), offset + 3, false),
        4 => ranges(u32_at(data, offset + 1)?, offset + 5, true),
        _ => Err(bad("FDSelect format")),
    }
}

/// The number of regions of each item variation data of the
/// VariationStore at `offset`: a 16-bit length, then an
/// ItemVariationStore.
fn region_counts(data: &[u8], offset: usize) -> Result<Vec<u16>> {
    let store = offset + 2;
    if u16_at(data, store)? != 1 {
        return Err(bad("ItemVariationStore format"));
    }
    let count = usize::from(u16_at(data, store + 6)?);
    (0..count)
        .map(|k| u16_at(data, store + u32_at(data, store + 8 + 4 * k)? + 4))
        .collect()
}

/// The local subroutines and the `vsindex` of the Private DICT of a Font
/// DICT.
fn private<'a>(
    data: &'a [u8],
    font_dict: &BTreeMap<u16, Vec<Fixed>>,
    keep: Keep<'a>,
) -> Result<(Vec<Bytes>, usize)> {
    let (Some(size), Some(offset)) = (
        dict_offset(font_dict, 18, 0)?,
        dict_offset(font_dict, 18, 1)?,
    ) else {
        return Ok((Vec::new(), 0));
    };
    let dict = parse_dict(
        data.get(offset..offset.saturating_add(size))
            .ok_or_else(|| bad("Private DICT"))?,
    )?;
    let subrs = match dict_offset(&dict, 19, 0)? {
        None => Vec::new(),
        Some(subrs) => parse_index(data, offset + subrs)?
            .into_iter()
            .map(keep)
            .collect(),
    };
    Ok((subrs, dict_offset(&dict, 22, 0)?.unwrap_or(0)))
}

pub(super) fn parse<'a>(data: &'a [u8], keep: Keep<'a>) -> Result<Cff> {
    if u8_at(data, 0)? != 2 {
        return Err(bad("CFF2 requires a CFF 2 header"));
    }
    let header_size = usize::from(u8_at(data, 2)?);
    let top_length = usize::from(u16_at(data, 3)?);
    let top = parse_dict(
        data.get(header_size..header_size + top_length)
            .ok_or_else(|| bad("Top DICT past the end"))?,
    )?;
    let global = parse_index(data, header_size + top_length)?;
    let t = Fixed::parse(b"0.001")?;
    let thousandth =
        crate::fixed::Matrix::new([t, Fixed::ZERO, Fixed::ZERO, t, Fixed::ZERO, Fixed::ZERO]);
    if font_matrix(&top)?.is_some_and(|m| m != thousandth) {
        return Err(Error::new(
            "unsupported CFF FontMatrix other than [0.001 0 0 0.001 0 0]",
        ));
    }
    let charstrings_at = dict_offset(&top, 17, 0)?.ok_or_else(|| bad("no CharStrings"))?;
    let charstrings: Vec<Bytes> = parse_index(data, charstrings_at)?
        .into_iter()
        .map(keep)
        .collect();
    let fd_array_at = dict_offset(&top, 1236, 0)?.ok_or_else(|| bad("no FDArray"))?;
    let (local, vsindex): (Vec<_>, Vec<_>) = parse_index(data, fd_array_at)?
        .into_iter()
        .map(|fd| private(data, &parse_dict(fd)?, keep))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    if local.is_empty() {
        return Err(bad("no Font DICT"));
    }
    let fd_select = match dict_offset(&top, 1237, 0)? {
        Some(at) => parse_fd_select(data, at, charstrings.len())?,
        None if local.len() == 1 => vec![0; charstrings.len()],
        None => return Err(bad("no FDSelect")),
    };
    if fd_select.iter().any(|&fd| usize::from(fd) >= local.len()) {
        return Err(bad("FDSelect refers to a missing Font DICT"));
    }
    let regions = match dict_offset(&top, 24, 0)? {
        Some(at) => region_counts(data, at)?,
        None => Vec::new(),
    };
    Ok(Cff {
        charstrings,
        global: global.into_iter().map(keep).collect(),
        local,
        fd_select: Some(fd_select),
        cid_to_gid: None,
        variations: Some(Variations { regions, vsindex }),
    })
}
