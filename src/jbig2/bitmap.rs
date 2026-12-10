//! The bitmaps of JBIG2: packed rows, 1 for black, and the budget of the
//! bytes the decoder makes and of its work (docs/adr/0070,
//! docs/adr/0021, docs/adr/0083).

use super::{corrupt, too_large};
use crate::error::Result;
use std::cell::Cell;
use std::rc::Rc;

/// The work of a call of `decode` (docs/adr/0083): the work done and its
/// limit, shared by every procedure and arithmetic decoder of the call.
#[derive(Clone)]
pub(crate) struct Work(Rc<(Cell<u64>, u64)>);

impl Work {
    pub(crate) fn new(limit: u64) -> Work {
        Work(Rc::new((Cell::new(0), limit)))
    }

    /// Adds `n` units of work, or fails, adding nothing, when they would
    /// pass the limit.
    #[inline]
    pub(crate) fn add(&self, n: u64) -> Result<()> {
        let (done, limit) = &*self.0;
        let after = done
            .get()
            .checked_add(n)
            .filter(|after| after <= limit)
            .ok_or_else(too_large)?;
        done.set(after);
        Ok(())
    }

    pub(crate) fn done(&self) -> u64 {
        self.0.0.get()
    }
}

/// The bytes of bitmaps the decoder may still make or draw, and the work
/// it may still do. Every region, symbol, pattern and placed symbol takes
/// its bytes from it, so that the memory and the work of a stream are
/// bounded whatever its data says.
pub(crate) struct Budget {
    bytes: usize,
    work: Work,
}

impl Budget {
    pub(crate) fn new(bytes: usize, work: Work) -> Budget {
        Budget { bytes, work }
    }

    pub(crate) fn take(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or_else(too_large)?;
        Ok(())
    }

    /// Adds `n` units of work.
    pub(crate) fn work(&self, n: u64) -> Result<()> {
        self.work.add(n)
    }

    /// The work of the call, for an arithmetic decoder.
    pub(crate) fn counter(&self) -> Work {
        self.work.clone()
    }
}

/// `rows × (1 + columns)` units of work, saturated: a loop over rows,
/// each over columns.
pub(crate) fn grid_work(rows: usize, columns: usize) -> u64 {
    let wide = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    wide(rows).saturating_mul(wide(columns).saturating_add(1))
}

/// A bitmap of `width × height` pixels, each row on `stride` bytes, the
/// first pixel the most significant bit, 1 for black.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bitmap {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) stride: usize,
    pub(crate) data: Vec<u8>,
}

/// The combination operators (T.88 7.4.1.5 and 6.4.5): how a pixel of a
/// bitmap is drawn over a pixel below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Or,
    And,
    Xor,
    Xnor,
    Replace,
}

impl Op {
    pub(crate) fn new(code: u8) -> Result<Op> {
        Ok(match code {
            0 => Op::Or,
            1 => Op::And,
            2 => Op::Xor,
            3 => Op::Xnor,
            4 => Op::Replace,
            _ => return Err(corrupt("combination operator")),
        })
    }

    fn apply(self, below: u8, above: u8) -> u8 {
        match self {
            Op::Or => below | above,
            Op::And => below & above,
            Op::Xor => below ^ above,
            Op::Xnor => !(below ^ above) & 1,
            Op::Replace => above,
        }
    }
}

impl Bitmap {
    /// A white bitmap, its bytes taken from `budget`.
    pub(crate) fn new(width: usize, height: usize, budget: &mut Budget) -> Result<Bitmap> {
        let stride = width.div_ceil(8);
        let bytes = stride.checked_mul(height).ok_or_else(too_large)?;
        budget.take(bytes)?;
        Ok(Bitmap {
            width,
            height,
            stride,
            data: vec![0; bytes],
        })
    }

    /// A bitmap of packed rows, as the MMR decoder writes them.
    pub(crate) fn packed(width: usize, height: usize, data: Vec<u8>) -> Bitmap {
        Bitmap {
            width,
            height,
            stride: width.div_ceil(8),
            data,
        }
    }

    /// Every pixel black (`true`) or white.
    pub(crate) fn fill(&mut self, black: bool) {
        self.data.fill(if black { 0xff } else { 0 });
    }

    /// The pixel at `(x, y)`, 0 outside the bitmap.
    #[inline]
    pub(crate) fn get(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return 0;
        }
        let (x, y) = (x as usize, y as usize);
        (self.data[y * self.stride + x / 8] >> (7 - x % 8)) & 1
    }

    /// Sets the pixel at `(x, y)`, inside the bitmap, to `v`.
    #[inline]
    pub(crate) fn set(&mut self, x: usize, y: usize, v: u8) {
        let i = y * self.stride + x / 8;
        let mask = 0x80 >> (x % 8);
        if v != 0 {
            self.data[i] |= mask;
        } else {
            self.data[i] &= !mask;
        }
    }

    /// Copies the row `from` over the row `to`.
    pub(crate) fn copy_row(&mut self, from: usize, to: usize) {
        let s = self.stride;
        self.data.copy_within(from * s..(from + 1) * s, to * s);
    }

    /// Draws `above` with its top left pixel at `(x, y)`, clipped to this
    /// bitmap; the rows and the columns drawn are work.
    pub(crate) fn compose(
        &mut self,
        above: &Bitmap,
        x: i64,
        y: i64,
        op: Op,
        budget: &Budget,
    ) -> Result<()> {
        let clip = |at: i64, len: usize, limit: usize| {
            let start = (-at).clamp(0, len as i64) as usize;
            let end = (limit as i64 - at).clamp(0, len as i64) as usize;
            start..end.max(start)
        };
        let columns = clip(x, above.width, self.width);
        let rows = clip(y, above.height, self.height);
        budget.work(grid_work(rows.len(), columns.len()))?;
        for v in rows {
            let ty = (y + v as i64) as usize;
            for u in columns.clone() {
                let tx = (x + u as i64) as usize;
                let below = self.get(tx as i64, ty as i64);
                let pixel = op.apply(below, above.get(u as i64, v as i64));
                if pixel != below {
                    self.set(tx, ty, pixel);
                }
            }
        }
        Ok(())
    }

    /// The columns `x..x + width` of every row, the bytes taken from
    /// `budget`.
    pub(crate) fn columns(&self, x: usize, width: usize, budget: &mut Budget) -> Result<Bitmap> {
        let mut out = Bitmap::new(width, self.height, budget)?;
        out.compose(self, -(x as i64), 0, Op::Replace, budget)?;
        Ok(out)
    }

    /// The pixels `x..x + width` of the rows `y..y + height`, 0 outside
    /// this bitmap, the bytes taken from `budget`.
    pub(crate) fn crop(
        &self,
        x: i64,
        y: i64,
        width: usize,
        height: usize,
        budget: &mut Budget,
    ) -> Result<Bitmap> {
        let mut out = Bitmap::new(width, height, budget)?;
        out.compose(self, -x, -y, Op::Replace, budget)?;
        Ok(out)
    }
}
