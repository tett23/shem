//! The symbol dictionary decoding (T.88 6.5 and 7.4.2).

use super::bitmap::{Bitmap, Budget, Op};
use super::generic::{self, Generic};
use super::huffman::{Bits, Table, standard};
use super::text::{self, Coder, Ids, Symbols, Text, Which};
use super::{MAX_SYMBOL_PIXELS, MAX_SYMBOLS, Reader, corrupt, too_large};
use crate::error::Result;
use crate::mq::Context;
use std::rc::Rc;

/// The contexts a dictionary keeps for the next one (T.88 7.4.2.2 2).
#[derive(Clone)]
pub(crate) struct Contexts {
    pub(crate) gb: Vec<Context>,
    pub(crate) gr: Vec<Context>,
}

/// A decoded dictionary: the symbols it exports and the contexts it
/// keeps.
pub(crate) struct Dictionary {
    pub(crate) exported: Vec<Rc<Bitmap>>,
    pub(crate) contexts: Option<Contexts>,
}

/// The number of bits of `n` codes, `ceil(log2(n))`.
pub(crate) fn code_length(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        usize::BITS - (n - 1).leading_zeros()
    }
}

/// The table a selector of the flags chooses (T.88 7.4.2.1.1 and
/// 7.4.3.1.1): `choices[selector]` is the number of a standard table,
/// [`USER`] for the next table of the referred table segments, or
/// [`NONE`] for none.
pub(crate) fn select(
    selector: u16,
    choices: &[u8],
    user: &mut impl Iterator<Item = Rc<Table>>,
) -> Result<Rc<Table>> {
    match choices.get(usize::from(selector)) {
        Some(&USER) => user.next().ok_or_else(|| corrupt("missing table segment")),
        Some(&n) if n != NONE => Ok(Rc::new(standard(n))),
        _ => Err(corrupt("table selection")),
    }
}

pub(crate) const USER: u8 = 0;
pub(crate) const NONE: u8 = 255;

/// Decodes a symbol dictionary segment of `data` over the input symbols.
pub(crate) fn decode(
    data: &[u8],
    inputs: &[Rc<Bitmap>],
    user: &mut impl Iterator<Item = Rc<Table>>,
    kept: Option<&Contexts>,
    budget: &mut Budget,
) -> Result<Dictionary> {
    let mut r = Reader::new(data);
    let flags = r.u16()?;
    let huffman = flags & 1 != 0;
    let refagg = flags & 2 != 0;
    let template = ((flags >> 10) & 3) as u8;
    let rtemplate = ((flags >> 12) & 1) as u8;
    let mut at = [(0, 0); 4];
    if !huffman {
        let n = if template == 0 { 4 } else { 1 };
        at[..n]
            .iter_mut()
            .try_for_each(|a| r.at().map(|p| *a = p))?;
    }
    let mut rat = [(0, 0); 2];
    if refagg && rtemplate == 0 {
        rat.iter_mut().try_for_each(|a| r.at().map(|p| *a = p))?;
    }
    let exported = r.u32()? as usize;
    let new = r.u32()? as usize;
    let total = inputs.len() + new;
    if new > MAX_SYMBOLS || exported > MAX_SYMBOLS || total > MAX_SYMBOLS {
        return Err(too_large());
    }
    let len = code_length(total);
    let kept = kept.filter(|_| flags & 0x100 != 0);
    let rest = r.rest();
    let mut c = if huffman {
        let mut tables = vec![
            (
                Which::Dh,
                select((flags >> 2) & 3, &[4, 5, NONE, USER], user)?,
            ),
            (
                Which::Dw,
                select((flags >> 4) & 3, &[2, 3, NONE, USER], user)?,
            ),
            (Which::Bmsize, select((flags >> 6) & 1, &[1, USER], user)?),
            (Which::Ai, select((flags >> 7) & 1, &[1, USER], user)?),
        ];
        let b1 = Rc::new(standard(1));
        let b15 = Rc::new(standard(15));
        tables.extend([
            (Which::Ex, Rc::clone(&b1)),
            (Which::Rsize, b1),
            (Which::Fs, Rc::new(standard(6))),
            (Which::Ds, Rc::new(standard(8))),
            (Which::Dt, Rc::new(standard(11))),
            (Which::Rdw, Rc::clone(&b15)),
            (Which::Rdh, Rc::clone(&b15)),
            (Which::Rdx, Rc::clone(&b15)),
            (Which::Rdy, b15),
        ]);
        Coder::huffman(Bits::new(rest), &tables, Ids::Fixed(len.max(1) as u8))
    } else {
        Coder::arith(rest, len, budget)
    };
    let mut gb = Vec::new();
    let mut gr = Vec::new();
    let contexts = |gb: &mut Vec<Context>, gr: &mut Vec<Context>| {
        if gb.is_empty() {
            *gb = kept.map_or_else(generic::generic_contexts, |k| k.gb.clone());
            *gr = kept.map_or_else(generic::refinement_contexts, |k| k.gr.clone());
        }
    };
    let mut symbols: Vec<Rc<Bitmap>> = Vec::new();
    let mut height = 0i64;
    while symbols.len() < new {
        height += c.value(Which::Dh)?;
        let h = usize::try_from(height).map_err(|_| corrupt("symbol height"))?;
        let mut width = 0i64;
        let mut widths = Vec::new();
        let first = symbols.len();
        while let Some(dw) = c.int(Which::Dw)? {
            if symbols.len() + widths.len() >= new {
                return Err(corrupt("too many symbols"));
            }
            width += dw;
            let w = usize::try_from(width).map_err(|_| corrupt("symbol width"))?;
            if w.checked_mul(h).is_none_or(|n| n > MAX_SYMBOL_PIXELS) {
                return Err(too_large());
            }
            if huffman && !refagg {
                widths.push(w);
                continue;
            }
            contexts(&mut gb, &mut gr);
            let bitmap = if !refagg {
                let g = Generic {
                    width: w,
                    height: h,
                    template,
                    tpgdon: false,
                    at,
                };
                let d = c.decoder().ok_or_else(|| corrupt("coder"))?;
                generic::decode(d, &mut gb, &g, None, budget)?
            } else {
                let known = Symbols {
                    first: inputs,
                    second: &symbols,
                };
                aggregate(&mut c, &mut gr, &known, w, h, rtemplate, rat, len, budget)?
            };
            symbols.push(Rc::new(bitmap));
        }
        if huffman && !refagg {
            if widths.is_empty() {
                return Err(corrupt("empty height class"));
            }
            collective(&mut c, &widths, h, budget, &mut symbols)?;
        } else if symbols.len() == first {
            return Err(corrupt("empty height class"));
        }
    }
    // The exported symbols (T.88 6.5.10): runs of flags, from not
    // exported.
    let mut out = Vec::new();
    let mut at = 0usize;
    let mut export = false;
    let mut runs = 0usize;
    while at < total {
        let run = usize::try_from(c.value(Which::Ex)?)
            .ok()
            .filter(|&n| n <= total - at)
            .ok_or_else(|| corrupt("export run"))?;
        runs += 1;
        if runs > 2 * total + 2 {
            return Err(corrupt("export run"));
        }
        if export {
            if out.len() + run > MAX_SYMBOLS {
                return Err(too_large());
            }
            out.extend((at..at + run).map(|i| {
                Rc::clone(match i.checked_sub(inputs.len()) {
                    None => &inputs[i],
                    Some(k) => &symbols[k],
                })
            }));
        }
        at += run;
        export = !export;
    }
    let retained = flags & 0x200 != 0;
    Ok(Dictionary {
        exported: out,
        contexts: retained.then(|| {
            contexts(&mut gb, &mut gr);
            Contexts { gb, gr }
        }),
    })
}

/// A symbol in refinement and aggregate coding (T.88 6.5.8.2).
#[allow(clippy::too_many_arguments)]
fn aggregate(
    c: &mut Coder,
    gr: &mut [Context],
    known: &Symbols,
    width: usize,
    height: usize,
    template: u8,
    at: [(i64, i64); 2],
    len: u32,
    budget: &mut Budget,
) -> Result<Bitmap> {
    let instances = c.value(Which::Ai)?;
    if instances == 1 {
        let id = match c {
            Coder::Arith { .. } => c.id()?,
            Coder::Huffman { bits, .. } => bits.read(len.max(1) as u8)? as usize,
        };
        let rdx = c.value(Which::Rdx)?;
        let rdy = c.value(Which::Rdy)?;
        let size = match c {
            Coder::Huffman { .. } => Some(
                usize::try_from(c.value(Which::Rsize)?).map_err(|_| corrupt("refinement size"))?,
            ),
            Coder::Arith { .. } => None,
        };
        let reference = known.get(id).ok_or_else(|| corrupt("symbol ID"))?;
        c.refine(
            gr, reference, width, height, rdx, rdy, template, at, size, budget,
        )
    } else if instances > 1 {
        let p = Text {
            width,
            height,
            instances: instances as u64,
            log_strips: 0,
            corner: 1,
            transposed: false,
            op: Op::Or,
            default: false,
            ds_offset: 0,
            refine: true,
            template,
            at,
        };
        text::decode(c, gr, &p, known, budget)
    } else {
        Err(corrupt("aggregate instances"))
    }
}

/// The collective bitmap of a height class in Huffman coding (T.88
/// 6.5.9), cut into its symbols.
fn collective(
    c: &mut Coder,
    widths: &[usize],
    height: usize,
    budget: &mut Budget,
    symbols: &mut Vec<Rc<Bitmap>>,
) -> Result<()> {
    let total = widths.iter().sum::<usize>();
    let size = usize::try_from(c.value(Which::Bmsize)?).map_err(|_| corrupt("bitmap size"))?;
    let bits = c.bits().ok_or_else(|| corrupt("coder"))?;
    let bitmap = if size == 0 {
        let mut b = Bitmap::new(total, height, budget)?;
        let data = bits.bytes(b.data.len())?;
        b.data.copy_from_slice(data);
        b
    } else {
        let data = bits.bytes(size)?;
        generic::mmr(data, total, height, budget)?.0
    };
    let mut x = 0;
    for &w in widths {
        symbols.push(Rc::new(bitmap.columns(x, w, budget)?));
        x += w;
    }
    Ok(())
}
