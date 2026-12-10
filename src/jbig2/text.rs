//! The text region decoding (T.88 6.4) and the coders that the text
//! regions and the symbol dictionaries share.

use super::bitmap::{Bitmap, Budget, Op};
use super::generic::{self, Arith, Id, Int, Refinement};
use super::huffman::{Bits, Table};
use super::{MAX_SYMBOL_PIXELS, corrupt, too_large};
use crate::error::Result;
use crate::mq::Context;
use std::borrow::Cow;
use std::rc::Rc;

/// The integers the procedures decode, each with its own contexts in
/// arithmetic coding and its own table in Huffman coding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    Dh,
    Dw,
    Bmsize,
    Ai,
    Ex,
    Dt,
    Fs,
    Ds,
    It,
    Ri,
    Rdw,
    Rdh,
    Rdx,
    Rdy,
    Rsize,
}

const WHICH: usize = 15;

/// How the symbol IDs are coded in Huffman coding.
pub(crate) enum Ids {
    Table(Box<Table>),
    /// Codes of a fixed number of bits (T.88 6.5.8.2.3).
    Fixed(u8),
}

/// The coder of a segment.
pub(crate) enum Coder<'a> {
    Arith {
        d: Arith<'a>,
        ints: Vec<Option<Int>>,
        id: Id,
    },
    Huffman {
        bits: Bits<'a>,
        tables: Vec<Option<Rc<Table>>>,
        ids: Ids,
    },
}

impl<'a> Coder<'a> {
    /// An arithmetic coder over `data`, its symbol IDs of `len` bits, its
    /// work counted in `budget`.
    pub(crate) fn arith(data: &'a [u8], len: u32, budget: &Budget) -> Coder<'a> {
        Coder::Arith {
            d: Arith::new(data, budget),
            ints: (0..WHICH).map(|_| None).collect(),
            id: Id::new(len),
        }
    }

    /// A Huffman coder over `bits` with the tables of `tables`.
    pub(crate) fn huffman(bits: Bits<'a>, tables: &[(Which, Rc<Table>)], ids: Ids) -> Coder<'a> {
        let mut all: Vec<Option<Rc<Table>>> = (0..WHICH).map(|_| None).collect();
        tables
            .iter()
            .for_each(|(w, t)| all[*w as usize] = Some(Rc::clone(t)));
        Coder::Huffman {
            bits,
            tables: all,
            ids,
        }
    }

    /// The next integer, `None` for the out-of-band value.
    pub(crate) fn int(&mut self, which: Which) -> Result<Option<i64>> {
        match self {
            Coder::Arith { d, ints, .. } => {
                ints[which as usize].get_or_insert_with(Int::new).decode(d)
            }
            Coder::Huffman { bits, tables, .. } => tables[which as usize]
                .as_ref()
                .ok_or_else(|| corrupt("Huffman table"))?
                .decode(bits),
        }
    }

    /// The next integer, which may not be the out-of-band value.
    pub(crate) fn value(&mut self, which: Which) -> Result<i64> {
        self.int(which)?.ok_or_else(|| corrupt("out-of-band value"))
    }

    /// The next symbol ID.
    pub(crate) fn id(&mut self) -> Result<usize> {
        match self {
            Coder::Arith { d, id, .. } => id.decode(d),
            Coder::Huffman { bits, ids, .. } => match ids {
                Ids::Table(t) => Ok(t.decode(bits)?.ok_or_else(|| corrupt("symbol ID"))? as usize),
                Ids::Fixed(n) => Ok(bits.read(*n)? as usize),
            },
        }
    }

    /// The refinement of `reference` to `width × height` at `(dx, dy)`,
    /// in the arithmetic coder of the segment, or in Huffman coding in
    /// the next `size` bytes with an arithmetic coder of their own (T.88
    /// 6.4.11).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refine(
        &mut self,
        gr: &mut [Context],
        reference: &Bitmap,
        width: usize,
        height: usize,
        dx: i64,
        dy: i64,
        template: u8,
        at: [(i64, i64); 2],
        size: Option<usize>,
        budget: &mut Budget,
    ) -> Result<Bitmap> {
        if width
            .checked_mul(height)
            .is_none_or(|n| n > MAX_SYMBOL_PIXELS)
        {
            return Err(too_large());
        }
        let r = Refinement {
            width,
            height,
            template,
            reference,
            dx,
            dy,
            tpgron: false,
            at,
        };
        match self {
            Coder::Arith { d, .. } => generic::refine(d, gr, &r, budget),
            Coder::Huffman { bits, .. } => {
                let data = bits.bytes(size.unwrap_or(0))?;
                generic::refine(&mut Arith::new(data, budget), gr, &r, budget)
            }
        }
    }

    pub(crate) fn bits(&mut self) -> Option<&mut Bits<'a>> {
        match self {
            Coder::Huffman { bits, .. } => Some(bits),
            Coder::Arith { .. } => None,
        }
    }

    pub(crate) fn decoder(&mut self) -> Option<&mut Arith<'a>> {
        match self {
            Coder::Arith { d, .. } => Some(d),
            Coder::Huffman { .. } => None,
        }
    }
}

/// The symbols a text region may place: the input symbols and then the
/// new ones.
pub(crate) struct Symbols<'s> {
    pub(crate) first: &'s [Rc<Bitmap>],
    pub(crate) second: &'s [Rc<Bitmap>],
}

impl Symbols<'_> {
    pub(crate) fn get(&self, id: usize) -> Option<&Bitmap> {
        match id.checked_sub(self.first.len()) {
            None => self.first.get(id).map(Rc::as_ref),
            Some(i) => self.second.get(i).map(Rc::as_ref),
        }
    }
}

/// The parameters of a text region (T.88 6.4.2).
pub(crate) struct Text {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) instances: u64,
    pub(crate) log_strips: u8,
    pub(crate) corner: u8,
    pub(crate) transposed: bool,
    pub(crate) op: Op,
    pub(crate) default: bool,
    pub(crate) ds_offset: i64,
    pub(crate) refine: bool,
    pub(crate) template: u8,
    pub(crate) at: [(i64, i64); 2],
}

/// Decodes a text region (T.88 6.4.5).
pub(crate) fn decode(
    c: &mut Coder,
    gr: &mut [Context],
    p: &Text,
    symbols: &Symbols,
    budget: &mut Budget,
) -> Result<Bitmap> {
    let mut region = Bitmap::new(p.width, p.height, budget)?;
    region.fill(p.default);
    let strips = 1i64 << p.log_strips;
    let right = p.corner & 2 != 0;
    let bottom = p.corner & 1 == 0;
    let mut strip_t = -c.value(Which::Dt)? * strips;
    let mut first_s = 0i64;
    let mut placed = 0u64;
    let overflow = || corrupt("coordinate out of range");
    while placed < p.instances {
        strip_t = strip_t
            .checked_add(c.value(Which::Dt)? * strips)
            .ok_or_else(overflow)?;
        first_s = first_s
            .checked_add(c.value(Which::Fs)?)
            .ok_or_else(overflow)?;
        let mut cursor = first_s;
        let mut first = true;
        loop {
            if !first {
                match c.int(Which::Ds)? {
                    None => break,
                    Some(ds) => {
                        cursor = cursor.checked_add(ds + p.ds_offset).ok_or_else(overflow)?
                    }
                }
            }
            first = false;
            if placed == p.instances {
                return Err(corrupt("too many symbol instances"));
            }
            let current_t = match c {
                _ if strips == 1 => 0,
                Coder::Arith { .. } => c.value(Which::It)?,
                Coder::Huffman { bits, .. } => i64::from(bits.read(p.log_strips)?),
            };
            let t = strip_t + current_t;
            let id = c.id()?;
            let refined = p.refine
                && match c {
                    Coder::Arith { .. } => c.value(Which::Ri)? != 0,
                    Coder::Huffman { bits, .. } => bits.bit()? == 1,
                };
            let symbol = symbols.get(id).ok_or_else(|| corrupt("symbol ID"))?;
            let bitmap = if refined {
                let rdw = c.value(Which::Rdw)?;
                let rdh = c.value(Which::Rdh)?;
                let rdx = c.value(Which::Rdx)?;
                let rdy = c.value(Which::Rdy)?;
                let size = match c {
                    Coder::Huffman { .. } => Some(
                        usize::try_from(c.value(Which::Rsize)?)
                            .map_err(|_| corrupt("refinement size"))?,
                    ),
                    Coder::Arith { .. } => None,
                };
                let size_of = |base: usize, delta: i64| {
                    usize::try_from(base as i64 + delta).map_err(|_| corrupt("refinement size"))
                };
                let (w, h) = (size_of(symbol.width, rdw)?, size_of(symbol.height, rdh)?);
                Cow::Owned(c.refine(
                    gr,
                    symbol,
                    w,
                    h,
                    (rdw >> 1) + rdx,
                    (rdh >> 1) + rdy,
                    p.template,
                    p.at,
                    size,
                    budget,
                )?)
            } else {
                Cow::Borrowed(symbol)
            };
            budget.take(bitmap.data.len().max(1))?;
            let (w, h) = (bitmap.width as i64, bitmap.height as i64);
            // The cursor moves to the reference corner, the symbol is
            // drawn, and the cursor moves past it (T.88 6.4.5 3 c x to
            // xiii).
            let (before, after) = match (p.transposed, right, bottom) {
                (false, true, _) => (w - 1, 0),
                (false, false, _) => (0, w - 1),
                (true, _, true) => (h - 1, 0),
                (true, _, false) => (0, h - 1),
            };
            cursor += before;
            let (x, y) = if p.transposed {
                (t, cursor)
            } else {
                (cursor, t)
            };
            let x = if right { x - w + 1 } else { x };
            let y = if bottom { y - h + 1 } else { y };
            region.compose(&bitmap, x, y, p.op, budget)?;
            cursor += after;
            placed += 1;
        }
    }
    Ok(region)
}
