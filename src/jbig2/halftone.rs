//! The pattern dictionary decoding (T.88 6.7) and the halftone region
//! decoding (T.88 6.6), with the gray-scale image decoding of Annex C.

use super::bitmap::{Bitmap, Budget, Op, grid_work};
use super::generic::{self, Arith, Generic};
use super::symbol::code_length;
use super::{MAX_SYMBOLS, Reader, corrupt, too_large};
use crate::error::Result;

/// Decodes a pattern dictionary segment into its patterns.
pub(crate) fn patterns(data: &[u8], budget: &mut Budget) -> Result<Vec<Bitmap>> {
    let mut r = Reader::new(data);
    let flags = r.u8()?;
    let mmr = flags & 1 != 0;
    let template = (flags >> 1) & 3;
    let (w, h) = (usize::from(r.u8()?), usize::from(r.u8()?));
    let count = r.u32()? as usize + 1;
    if count > MAX_SYMBOLS {
        return Err(too_large());
    }
    if w == 0 || h == 0 {
        return Err(corrupt("pattern size"));
    }
    let width = count * w;
    let collective = if mmr {
        generic::mmr(r.rest(), width, h, budget)?.0
    } else {
        let g = Generic {
            width,
            height: h,
            template,
            tpgdon: false,
            at: [(-(w as i64), 0), (-3, -1), (2, -2), (-2, -2)],
        };
        let mut d = Arith::new(r.rest(), budget);
        generic::decode(&mut d, &mut generic::generic_contexts(), &g, None, budget)?
    };
    (0..count)
        .map(|i| collective.columns(i * w, w, budget))
        .collect()
}

/// Decodes a halftone region of `width × height` from the data after its
/// region segment information.
pub(crate) fn region(
    r: &mut Reader,
    width: usize,
    height: usize,
    patterns: &[Bitmap],
    budget: &mut Budget,
) -> Result<Bitmap> {
    let flags = r.u8()?;
    let mmr = flags & 1 != 0;
    let template = (flags >> 1) & 3;
    let skip = flags & 8 != 0;
    let op = Op::new((flags >> 4) & 7)?;
    let default = flags & 0x80 != 0;
    let (gw, gh) = (r.u32()? as usize, r.u32()? as usize);
    let (gx, gy) = (i64::from(r.i32()?), i64::from(r.i32()?));
    let (rx, ry) = (i64::from(r.u16()?), i64::from(r.u16()?));
    let first = patterns.first().ok_or_else(|| corrupt("no patterns"))?;
    let (pw, ph) = (first.width as i64, first.height as i64);
    let mut out = Bitmap::new(width, height, budget)?;
    out.fill(default);
    // A cell of the grid is at least a bit of work.
    budget.take(gw.checked_mul(gh).ok_or_else(too_large)?.div_ceil(8))?;
    // The decoding of the gray-scale image is work over the grid
    // (docs/adr/0083).
    budget.work(grid_work(gh, gw))?;
    let place = |mg: usize, ng: usize| {
        let (m, n) = (mg as i64, ng as i64);
        ((gx + m * ry + n * rx) >> 8, (gy + m * rx - n * ry) >> 8)
    };
    // The cells whose patterns fall outside the region (T.88 6.6.5.1).
    let skipped = if skip {
        let mut s = Bitmap::new(gw, gh, budget)?;
        (0..gh).for_each(|mg| {
            (0..gw).for_each(|ng| {
                let (x, y) = place(mg, ng);
                if x + pw <= 0 || x >= width as i64 || y + ph <= 0 || y >= height as i64 {
                    s.set(ng, mg, 1);
                }
            })
        });
        Some(s)
    } else {
        None
    };
    // The bit planes of the gray-scale image, from the most significant
    // (T.88 C.5).
    let bpp = code_length(patterns.len());
    let data = r.rest();
    let mut planes: Vec<Bitmap> = Vec::new();
    if mmr {
        let mut at = 0;
        for _ in 0..bpp {
            let (plane, read) = generic::mmr(&data[at.min(data.len())..], gw, gh, budget)?;
            at += read;
            planes.push(plane);
        }
    } else {
        let g = Generic {
            width: gw,
            height: gh,
            template,
            tpgdon: false,
            at: [
                (if template <= 1 { 3 } else { 2 }, -1),
                (-3, -1),
                (2, -2),
                (-2, -2),
            ],
        };
        let mut d = Arith::new(data, budget);
        let mut cx = generic::generic_contexts();
        for _ in 0..bpp {
            planes.push(generic::decode(
                &mut d,
                &mut cx,
                &g,
                skipped.as_ref(),
                budget,
            )?);
        }
    }
    // Gray code to binary: each plane is XORed with the one above it.
    for j in 1..planes.len() {
        let (above, below) = planes.split_at_mut(j);
        below[0]
            .data
            .iter_mut()
            .zip(&above[j - 1].data)
            .for_each(|(b, a)| *b ^= a);
    }
    // The placing of the patterns is work over the grid too.
    budget.work(grid_work(gh, gw))?;
    for mg in 0..gh {
        for ng in 0..gw {
            let value = planes.iter().fold(0usize, |v, plane| {
                v << 1 | usize::from(plane.get(ng as i64, mg as i64))
            });
            let pattern = &patterns[value.min(patterns.len() - 1)];
            let (x, y) = place(mg, ng);
            out.compose(pattern, x, y, op, budget)?;
        }
    }
    Ok(out)
}
