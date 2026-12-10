//! JBIG2 (ITU-T T.88) for `JBIG2Decode` streams (docs/adr/0070).
//!
//! The decoder reads the embedded form of ISO 32000-2 7.4.7: the segments
//! of one page, without the file header, after the segments of the
//! `JBIG2Globals` stream. It decodes the symbol dictionaries, the text
//! regions, the pattern dictionaries, the halftone regions, the generic
//! regions in arithmetic coding and in MMR, the generic refinement
//! regions, the page information, the stripes and the table segments,
//! and skips the profiles and the extensions. Another type of segment is
//! an error.
//!
//! JBIG2 has 1 for black; the output is the page inverted, so that 0 is
//! black in the samples of DeviceGray.
//!
//! Everything is integer arithmetic. The page is bounded by the limit of
//! the caller and by the expansion limit (docs/adr/0021); every other
//! bitmap takes its bytes from a budget of the same size, so that a
//! stream is refused before it allocates past it.

use crate::error::{Error, Result};
use crate::flate;
use bitmap::{Bitmap, Budget, Op, Work};
use generic::Arith;
use huffman::Table;
use std::collections::BTreeMap;
use std::rc::Rc;
use symbol::{Contexts, NONE, USER, select};
use text::{Coder, Ids, Symbols, Text, Which};

mod bitmap;
mod generic;
mod halftone;
mod huffman;
mod symbol;
mod text;

#[cfg(test)]
pub(crate) mod tests;

/// The most symbols of a symbol dictionary, its input or its export,
/// and the most patterns of a pattern dictionary.
pub const MAX_SYMBOLS: usize = 1 << 20;

/// The most pixels of a symbol.
pub const MAX_SYMBOL_PIXELS: usize = 1 << 24;

/// The longest chain of segments, each referring to the one before it.
pub const MAX_DEPTH: usize = 1 << 16;

/// The most bytes of the page, and of the other bitmaps a stream makes
/// and draws (docs/adr/0021).
pub const MAX_BYTES: usize = 1 << 26;

/// Decodes the segments of `globals` and then of `data`, the embedded
/// form of a page (ISO 32000-2 7.4.7), into rows of packed samples, each
/// row on a byte, 0 for black. The page has at most `limit` bytes, and the
/// work of the call at most [`work_limit`]`(limit)` units (docs/adr/0083).
pub fn decode(data: &[u8], globals: &[u8], limit: usize) -> Result<Vec<u8>> {
    decode_counting(data, globals, limit).0
}

/// The most work of a call of [`decode`] whose page has at most `limit`
/// bytes: `min(64 × limit + 2^20, 2^30)` (docs/adr/0083).
pub(crate) fn work_limit(limit: usize) -> u64 {
    u64::try_from(limit)
        .unwrap_or(u64::MAX)
        .saturating_mul(64)
        .saturating_add(1 << 20)
        .min(1 << 30)
}

/// [`decode`], and the work it did.
pub(crate) fn decode_counting(data: &[u8], globals: &[u8], limit: usize) -> (Result<Vec<u8>>, u64) {
    decode_within(data, globals, limit, work_limit(limit))
}

/// [`decode`] with at most `work` units of work, and the work it did.
pub(crate) fn decode_within(
    data: &[u8],
    globals: &[u8],
    limit: usize,
    work: u64,
) -> (Result<Vec<u8>>, u64) {
    let counter = Work::new(work);
    let mut state = State {
        page: None,
        segments: BTreeMap::new(),
        budget: Budget::new(MAX_BYTES, counter.clone()),
        limit,
    };
    let result = state
        .read(globals)
        .and_then(|()| state.read(data))
        .and_then(|()| state.page.ok_or_else(|| corrupt("no page information")))
        .map(|page| page.bitmap.data.into_iter().map(|b| !b).collect());
    (result, counter.done())
}

fn too_large() -> Error {
    Error::new("JBIG2 data too large")
}

fn corrupt(what: &str) -> Error {
    Error::new(format!("corrupt JBIG2 data: {what}"))
}

/// The bytes of a segment, read from the front.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data }
    }

    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .data
            .split_at_checked(n)
            .ok_or_else(|| corrupt("truncated segment"))?;
        self.data = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("N bytes"))
    }

    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    pub(crate) fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub(crate) fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    /// An adaptive template pixel: two signed bytes.
    pub(crate) fn at(&mut self) -> Result<(i64, i64)> {
        let [x, y] = self.array::<2>()?;
        Ok((i64::from(x as i8), i64::from(y as i8)))
    }

    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data
    }

    fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// A segment header (T.88 7.2) and its data.
struct Segment<'a> {
    number: u32,
    kind: u8,
    refs: Vec<u32>,
    data: &'a [u8],
}

/// Reads the next segment.
fn segment<'a>(r: &mut Reader<'a>) -> Result<Segment<'a>> {
    let number = r.u32()?;
    let flags = r.u8()?;
    let kind = flags & 0x3f;
    let count = r.u8()?;
    let count = match count >> 5 {
        n @ 0..=4 => usize::from(n),
        7 => {
            let long = u32::from_be_bytes([count, r.u8()?, r.u8()?, r.u8()?]) & 0x1fff_ffff;
            let count = long as usize;
            r.take((count + 8) / 8)?;
            count
        }
        _ => return Err(corrupt("referred-to segment count")),
    };
    let size = match number {
        0..=256 => 1,
        257..=65536 => 2,
        _ => 4,
    };
    if count.checked_mul(size).is_none_or(|n| n > r.rest().len()) {
        return Err(corrupt("truncated segment"));
    }
    let refs = (0..count)
        .map(|_| {
            Ok(match size {
                1 => u32::from(r.u8()?),
                2 => u32::from(r.u16()?),
                _ => r.u32()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    r.take(if flags & 0x40 != 0 { 4 } else { 1 })?;
    let length = r.u32()?;
    let data = if length == 0xffff_ffff {
        r.take(unknown_length(kind, r.rest())?)?
    } else {
        r.take(length as usize)?
    };
    Ok(Segment {
        number,
        kind,
        refs,
        data,
    })
}

/// The length of an immediate generic region whose header does not say
/// it (T.88 7.2.7): up to its end marker, 0xFFAC in arithmetic coding
/// and 0x0000 in MMR, and the row count after it, which is the height of
/// the region.
fn unknown_length(kind: u8, data: &[u8]) -> Result<usize> {
    if !matches!(kind, 38 | 39) || data.len() < 18 {
        return Err(corrupt("unknown segment length"));
    }
    let height = &data[4..8];
    let marker: [u8; 2] = if data[17] & 1 != 0 {
        [0, 0]
    } else {
        [0xff, 0xac]
    };
    let pattern: Vec<u8> = marker.iter().chain(height).copied().collect();
    data.windows(6)
        .position(|w| w == pattern.as_slice())
        .map(|at| at + 6)
        .ok_or_else(|| corrupt("unknown segment length"))
}

/// What a segment leaves for the segments after it.
enum Stored {
    Symbols {
        exported: Vec<Rc<Bitmap>>,
        contexts: Option<Contexts>,
    },
    Patterns(Vec<Bitmap>),
    Region(Bitmap),
    Table(Rc<Table>),
    Nothing,
}

/// The page buffer (T.88 7.4.8).
struct Page {
    bitmap: Bitmap,
    default: bool,
    op: Op,
    override_op: bool,
    /// Whether the height grows with the stripes.
    striped: bool,
}

/// The region segment information (T.88 7.4.1).
struct RegionInfo {
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    op: Op,
}

fn region_info(r: &mut Reader) -> Result<RegionInfo> {
    let (width, height) = (r.u32()? as usize, r.u32()? as usize);
    let (x, y) = (i64::from(r.u32()?), i64::from(r.u32()?));
    let flags = r.u8()?;
    if flags & 8 != 0 {
        return Err(Error::new("unsupported JBIG2 colour extension"));
    }
    Ok(RegionInfo {
        width,
        height,
        x,
        y,
        op: Op::new(flags & 7)?,
    })
}

struct State {
    page: Option<Page>,
    /// The segments by number, with the depth of their chain.
    segments: BTreeMap<u32, (usize, Stored)>,
    budget: Budget,
    limit: usize,
}

impl State {
    fn read(&mut self, data: &[u8]) -> Result<()> {
        let mut r = Reader::new(data);
        while !r.is_empty() {
            let s = segment(&mut r)?;
            let depth = 1 + s
                .refs
                .iter()
                .filter_map(|n| self.segments.get(n).map(|(d, _)| *d))
                .max()
                .unwrap_or(0);
            if depth > MAX_DEPTH {
                return Err(too_large());
            }
            let stored = self.segment(&s)?;
            self.segments.insert(s.number, (depth, stored));
        }
        Ok(())
    }

    /// The segments `refs` refers to, in order.
    fn referred<'s>(&'s self, refs: &'s [u32]) -> impl Iterator<Item = &'s Stored> + 's {
        refs.iter()
            .filter_map(|n| self.segments.get(n).map(|(_, s)| s))
    }

    /// The symbols the segments `refs` export, in order; an error as soon
    /// as they pass [`MAX_SYMBOLS`] (docs/adr/0083).
    fn symbols(&self, refs: &[u32]) -> Result<Vec<Rc<Bitmap>>> {
        self.referred(refs)
            .filter_map(|s| match s {
                Stored::Symbols { exported, .. } => Some(exported),
                _ => None,
            })
            .try_fold(Vec::new(), |mut out, exported| {
                if out.len() + exported.len() > MAX_SYMBOLS {
                    return Err(too_large());
                }
                out.extend(exported.iter().cloned());
                Ok(out)
            })
    }

    fn tables(&self, refs: &[u32]) -> Vec<Rc<Table>> {
        self.referred(refs)
            .filter_map(|s| match s {
                Stored::Table(t) => Some(Rc::clone(t)),
                _ => None,
            })
            .collect()
    }

    fn segment(&mut self, s: &Segment) -> Result<Stored> {
        let mut r = Reader::new(s.data);
        match s.kind {
            0 => {
                let inputs = self.symbols(&s.refs)?;
                let kept = self
                    .referred(&s.refs)
                    .filter_map(|s| match s {
                        Stored::Symbols { contexts, .. } => Some(contexts.as_ref()),
                        _ => None,
                    })
                    .last()
                    .flatten()
                    .cloned();
                let mut user = self.tables(&s.refs).into_iter();
                let d =
                    symbol::decode(s.data, &inputs, &mut user, kept.as_ref(), &mut self.budget)?;
                Ok(Stored::Symbols {
                    exported: d.exported,
                    contexts: d.contexts,
                })
            }
            4 | 6 | 7 => {
                let info = region_info(&mut r)?;
                let bitmap = self.text_region(&mut r, &info, &s.refs)?;
                self.place(s.kind, info, bitmap)
            }
            16 => Ok(Stored::Patterns(halftone::patterns(
                s.data,
                &mut self.budget,
            )?)),
            20 | 22 | 23 => {
                let info = region_info(&mut r)?;
                let patterns = s
                    .refs
                    .iter()
                    .find_map(|n| match self.segments.get(n) {
                        Some((_, Stored::Patterns(p))) => Some(p),
                        _ => None,
                    })
                    .ok_or_else(|| corrupt("missing pattern dictionary"))?;
                let bitmap =
                    halftone::region(&mut r, info.width, info.height, patterns, &mut self.budget);
                self.place(s.kind, info, bitmap?)
            }
            36 | 38 | 39 => {
                let info = region_info(&mut r)?;
                let bitmap = self.generic_region(&mut r, &info)?;
                self.place(s.kind, info, bitmap)
            }
            40 | 42 | 43 => {
                let info = region_info(&mut r)?;
                let bitmap = self.refinement_region(&mut r, &info, &s.refs)?;
                self.place(s.kind, info, bitmap)
            }
            48 => self.page_information(&mut r),
            50 => {
                let row = r.u32()? as usize;
                let page = self
                    .page
                    .as_mut()
                    .ok_or_else(|| corrupt("no page information"))?;
                if page.striped {
                    grow(page, row.saturating_add(1), self.limit)?;
                }
                Ok(Stored::Nothing)
            }
            49 | 51 | 52 | 62 => Ok(Stored::Nothing),
            53 => Ok(Stored::Table(Rc::new(huffman::user(s.data)?))),
            kind => Err(Error::new(format!("unsupported JBIG2 segment {kind}"))),
        }
    }

    fn page_information(&mut self, r: &mut Reader) -> Result<Stored> {
        if self.page.is_some() {
            return Err(corrupt("second page information"));
        }
        let (width, height) = (r.u32()? as usize, r.u32()?);
        r.take(8)?;
        let flags = r.u8()?;
        let _striping = r.u16()?;
        let striped = height == 0xffff_ffff;
        let rows = if striped { 0 } else { height as usize };
        let bytes = width.div_ceil(8).checked_mul(rows).ok_or_else(too_large)?;
        if bytes > MAX_BYTES {
            return Err(too_large());
        }
        if bytes > self.limit {
            return Err(flate::too_large(self.limit));
        }
        let default = flags & 4 != 0;
        let mut bitmap = Bitmap::new(width, rows, &mut Budget::new(bytes, self.budget.counter()))?;
        bitmap.fill(default);
        self.page = Some(Page {
            bitmap,
            default,
            op: Op::new((flags >> 3) & 3)?,
            override_op: flags & 0x40 != 0,
            striped,
        });
        Ok(Stored::Nothing)
    }

    /// Keeps an intermediate region, or draws an immediate one on the
    /// page.
    fn place(&mut self, kind: u8, info: RegionInfo, bitmap: Bitmap) -> Result<Stored> {
        if matches!(kind, 4 | 20 | 36 | 40) {
            return Ok(Stored::Region(bitmap));
        }
        let page = self
            .page
            .as_mut()
            .ok_or_else(|| corrupt("no page information"))?;
        if page.striped {
            let bottom = info.y.saturating_add(bitmap.height as i64);
            grow(page, bottom as usize, self.limit)?;
        }
        let op = if page.override_op { info.op } else { page.op };
        page.bitmap
            .compose(&bitmap, info.x, info.y, op, &self.budget)?;
        Ok(Stored::Nothing)
    }

    fn generic_region(&mut self, r: &mut Reader, info: &RegionInfo) -> Result<Bitmap> {
        let flags = r.u8()?;
        if flags & 0x10 != 0 {
            return Err(Error::new("unsupported JBIG2 extended template"));
        }
        if flags & 1 != 0 {
            return Ok(generic::mmr(r.rest(), info.width, info.height, &mut self.budget)?.0);
        }
        let template = (flags >> 1) & 3;
        let mut at = [(0, 0); 4];
        let n = if template == 0 { 4 } else { 1 };
        at[..n]
            .iter_mut()
            .try_for_each(|a| r.at().map(|p| *a = p))?;
        let g = generic::Generic {
            width: info.width,
            height: info.height,
            template,
            tpgdon: flags & 8 != 0,
            at,
        };
        let mut d = Arith::new(r.rest(), &self.budget);
        generic::decode(
            &mut d,
            &mut generic::generic_contexts(),
            &g,
            None,
            &mut self.budget,
        )
    }

    fn refinement_region(
        &mut self,
        r: &mut Reader,
        info: &RegionInfo,
        refs: &[u32],
    ) -> Result<Bitmap> {
        let flags = r.u8()?;
        let template = flags & 1;
        let mut at = [(0, 0); 2];
        if template == 0 {
            at.iter_mut().try_for_each(|a| r.at().map(|p| *a = p))?;
        }
        // The reference: the region the segment refers to, or the page
        // under the region (T.88 7.4.7.5).
        let referred = self.referred(refs).find_map(|s| match s {
            Stored::Region(b) => Some(b.clone()),
            _ => None,
        });
        let reference = match referred {
            Some(b) => b,
            None => {
                let page = self
                    .page
                    .as_ref()
                    .ok_or_else(|| corrupt("no page information"))?;
                page.bitmap
                    .crop(info.x, info.y, info.width, info.height, &mut self.budget)?
            }
        };
        let refinement = generic::Refinement {
            width: info.width,
            height: info.height,
            template,
            reference: &reference,
            dx: 0,
            dy: 0,
            tpgron: flags & 2 != 0,
            at,
        };
        let mut d = Arith::new(r.rest(), &self.budget);
        generic::refine(
            &mut d,
            &mut generic::refinement_contexts(),
            &refinement,
            &mut self.budget,
        )
    }

    fn text_region(&mut self, r: &mut Reader, info: &RegionInfo, refs: &[u32]) -> Result<Bitmap> {
        let flags = r.u16()?;
        let huffman = flags & 1 != 0;
        let refine = flags & 2 != 0;
        let template = ((flags >> 15) & 1) as u8;
        let huffman_flags = if huffman { r.u16()? } else { 0 };
        let mut at = [(0, 0); 2];
        if refine && template == 0 {
            at.iter_mut().try_for_each(|a| r.at().map(|p| *a = p))?;
        }
        let instances = u64::from(r.u32()?);
        let symbols = self.symbols(refs)?;
        // SBDSOFFSET, five bits in two's complement.
        let ds_offset = i64::from((flags >> 10) & 0x1f) - i64::from(flags & 0x4000 != 0) * 32;
        let p = Text {
            width: info.width,
            height: info.height,
            instances,
            log_strips: ((flags >> 2) & 3) as u8,
            corner: ((flags >> 4) & 3) as u8,
            transposed: flags & 0x40 != 0,
            op: Op::new(((flags >> 7) & 3) as u8)?,
            default: flags & 0x200 != 0,
            ds_offset,
            refine,
            template,
            at,
        };
        let rest = r.rest();
        let mut c = if huffman {
            let mut user = self.tables(refs).into_iter();
            let h = huffman_flags;
            let tables = [
                (Which::Fs, select(h & 3, &[6, 7, NONE, USER], &mut user)?),
                (
                    Which::Ds,
                    select((h >> 2) & 3, &[8, 9, 10, USER], &mut user)?,
                ),
                (
                    Which::Dt,
                    select((h >> 4) & 3, &[11, 12, 13, USER], &mut user)?,
                ),
                (
                    Which::Rdw,
                    select((h >> 6) & 3, &[14, 15, NONE, USER], &mut user)?,
                ),
                (
                    Which::Rdh,
                    select((h >> 8) & 3, &[14, 15, NONE, USER], &mut user)?,
                ),
                (
                    Which::Rdx,
                    select((h >> 10) & 3, &[14, 15, NONE, USER], &mut user)?,
                ),
                (
                    Which::Rdy,
                    select((h >> 12) & 3, &[14, 15, NONE, USER], &mut user)?,
                ),
                (Which::Rsize, select((h >> 14) & 1, &[1, USER], &mut user)?),
            ];
            let mut bits = huffman::Bits::new(rest);
            let ids = huffman::symbol_ids(&mut bits, symbols.len())?;
            Coder::huffman(bits, &tables, Ids::Table(Box::new(ids)))
        } else {
            Coder::arith(rest, symbol::code_length(symbols.len()), &self.budget)
        };
        let known = Symbols {
            first: &symbols,
            second: &[],
        };
        let mut gr = if refine {
            generic::refinement_contexts()
        } else {
            Vec::new()
        };
        text::decode(&mut c, &mut gr, &p, &known, &mut self.budget)
    }
}

/// Grows a striped page to `rows` rows of its default pixel.
fn grow(page: &mut Page, rows: usize, limit: usize) -> Result<()> {
    let b = &mut page.bitmap;
    if rows <= b.height {
        return Ok(());
    }
    let bytes = b.stride.checked_mul(rows).ok_or_else(too_large)?;
    if bytes > MAX_BYTES {
        return Err(too_large());
    }
    if bytes > limit {
        return Err(flate::too_large(limit));
    }
    b.data.resize(bytes, if page.default { 0xff } else { 0 });
    b.height = rows;
    Ok(())
}
