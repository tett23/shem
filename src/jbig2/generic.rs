//! The generic region decoding (T.88 6.2) and the generic refinement
//! region decoding (T.88 6.3), and the integer and symbol ID decoders of
//! Annex A that the other procedures share.

use super::bitmap::{Bitmap, Budget, Work};
use crate::ccitt;
use crate::error::Result;
use crate::mq::{Context, Decoder};

/// The arithmetic decoder of JBIG2: the MQ-decoder that JPEG 2000 shares,
/// each decoding a unit of the work of the call (docs/adr/0083).
pub(crate) struct Arith<'a> {
    d: Decoder<'a>,
    work: Work,
}

impl<'a> Arith<'a> {
    /// A decoder over `data`, its work counted in `budget`.
    pub(crate) fn new(data: &'a [u8], budget: &Budget) -> Arith<'a> {
        Arith {
            d: Decoder::new(data),
            work: budget.counter(),
        }
    }

    /// The next decision in the context `cx`, or the error when it would
    /// pass the limit of the work.
    #[inline]
    pub(crate) fn decode(&mut self, cx: &mut Context) -> Result<u8> {
        self.work.add(1)?;
        Ok(self.d.decode(cx))
    }
}

/// The contexts of the generic region decoding: 2^16, the most a
/// template uses.
pub(crate) fn generic_contexts() -> Vec<Context> {
    vec![Context::default(); 1 << 16]
}

/// The contexts of the refinement decoding: 2^13.
pub(crate) fn refinement_contexts() -> Vec<Context> {
    vec![Context::default(); 1 << 13]
}

/// The parameters of a generic region in arithmetic coding.
pub(crate) struct Generic {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) template: u8,
    pub(crate) tpgdon: bool,
    /// The adaptive template pixels; a template other than 0 uses the
    /// first one.
    pub(crate) at: [(i64, i64); 4],
}

/// The context of the pixel at `(x, y)` (T.88 6.2.5.3, the bits in the
/// order of its figures 3 to 6).
#[inline]
fn context(g: &Generic, b: &Bitmap, x: i64, y: i64) -> usize {
    let p = |dx: i64, dy: i64| usize::from(b.get(x + dx, y + dy));
    let a = |i: usize| p(g.at[i].0, g.at[i].1);
    match g.template {
        0 => {
            p(-1, 0)
                | p(-2, 0) << 1
                | p(-3, 0) << 2
                | p(-4, 0) << 3
                | a(0) << 4
                | p(2, -1) << 5
                | p(1, -1) << 6
                | p(0, -1) << 7
                | p(-1, -1) << 8
                | p(-2, -1) << 9
                | a(1) << 10
                | a(2) << 11
                | p(1, -2) << 12
                | p(0, -2) << 13
                | p(-1, -2) << 14
                | a(3) << 15
        }
        1 => {
            p(-1, 0)
                | p(-2, 0) << 1
                | p(-3, 0) << 2
                | a(0) << 3
                | p(2, -1) << 4
                | p(1, -1) << 5
                | p(0, -1) << 6
                | p(-1, -1) << 7
                | p(-2, -1) << 8
                | p(2, -2) << 9
                | p(1, -2) << 10
                | p(0, -2) << 11
                | p(-1, -2) << 12
        }
        2 => {
            p(-1, 0)
                | p(-2, 0) << 1
                | a(0) << 2
                | p(1, -1) << 3
                | p(0, -1) << 4
                | p(-1, -1) << 5
                | p(-2, -1) << 6
                | p(1, -2) << 7
                | p(0, -2) << 8
                | p(-1, -2) << 9
        }
        _ => {
            p(-1, 0)
                | p(-2, 0) << 1
                | p(-3, 0) << 2
                | p(-4, 0) << 3
                | a(0) << 4
                | p(1, -1) << 5
                | p(0, -1) << 6
                | p(-1, -1) << 7
                | p(-2, -1) << 8
                | p(-3, -1) << 9
        }
    }
}

/// Decodes a generic region in arithmetic coding (T.88 6.2.5), the
/// pixels of `skip` white. Each row is a unit of work.
pub(crate) fn decode(
    d: &mut Arith,
    cx: &mut [Context],
    g: &Generic,
    skip: Option<&Bitmap>,
    budget: &mut Budget,
) -> Result<Bitmap> {
    let mut b = Bitmap::new(g.width, g.height, budget)?;
    // The context of SLTP (T.88 6.2.5.7).
    let sltp = [0x9b25, 0x0795, 0x00e5, 0x0195][usize::from(g.template & 3)];
    let mut ltp = 0;
    for y in 0..g.height {
        budget.work(1)?;
        if g.tpgdon {
            ltp ^= d.decode(&mut cx[sltp])?;
            if ltp == 1 {
                if y > 0 {
                    b.copy_row(y - 1, y);
                }
                continue;
            }
        }
        for x in 0..g.width {
            if skip.is_some_and(|s| s.get(x as i64, y as i64) == 1) {
                continue;
            }
            let c = context(g, &b, x as i64, y as i64);
            if d.decode(&mut cx[c])? == 1 {
                b.set(x, y, 1);
            }
        }
    }
    Ok(b)
}

/// Decodes a generic region in MMR (T.88 6.2.6) from the start of
/// `data`; returns it and the bytes read. Its height is its work.
pub(crate) fn mmr(
    data: &[u8],
    width: usize,
    height: usize,
    budget: &mut Budget,
) -> Result<(Bitmap, usize)> {
    let empty = Bitmap::new(width, height, budget)?;
    budget.work(u64::try_from(height).unwrap_or(u64::MAX))?;
    if width == 0 || height == 0 {
        return Ok((empty, 0));
    }
    let (rows, read) = ccitt::decode_mmr(data, width, height, empty.data.len())?;
    Ok((Bitmap::packed(width, height, rows), read))
}

/// The parameters of a refinement.
pub(crate) struct Refinement<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) template: u8,
    pub(crate) reference: &'a Bitmap,
    pub(crate) dx: i64,
    pub(crate) dy: i64,
    pub(crate) tpgron: bool,
    /// The adaptive pixels of template 0: of the bitmap, of the reference.
    pub(crate) at: [(i64, i64); 2],
}

/// The context of the pixel at `(x, y)` (T.88 6.3.5.3): the pixels of
/// the bitmap and then of the reference, the first the most significant
/// bit.
#[inline]
fn refinement_context(r: &Refinement, b: &Bitmap, x: i64, y: i64) -> usize {
    let p = |dx: i64, dy: i64| usize::from(b.get(x + dx, y + dy));
    let (rx, ry) = (x - r.dx, y - r.dy);
    let q = |dx: i64, dy: i64| usize::from(r.reference.get(rx + dx, ry + dy));
    if r.template == 0 {
        let (a, ra) = (r.at[0], r.at[1]);
        p(0, -1) << 12
            | p(1, -1) << 11
            | p(-1, 0) << 10
            | p(a.0, a.1) << 9
            | q(0, -1) << 8
            | q(1, -1) << 7
            | q(-1, 0) << 6
            | q(0, 0) << 5
            | q(1, 0) << 4
            | q(-1, 1) << 3
            | q(0, 1) << 2
            | q(1, 1) << 1
            | q(ra.0, ra.1)
    } else {
        p(-1, -1) << 9
            | p(0, -1) << 8
            | p(1, -1) << 7
            | p(-1, 0) << 6
            | q(0, -1) << 5
            | q(-1, 0) << 4
            | q(0, 0) << 3
            | q(1, 0) << 2
            | q(0, 1) << 1
            | q(1, 1)
    }
}

/// The value of the 3 × 3 pixels of the reference around `(x, y)` when
/// they are all the same (TPGRPIX and TPGRVAL of T.88 6.3.5.6).
fn typical(reference: &Bitmap, x: i64, y: i64) -> Option<u8> {
    let v = reference.get(x, y);
    (-1..=1)
        .all(|j| (-1..=1).all(|i| reference.get(x + i, y + j) == v))
        .then_some(v)
}

/// Decodes a generic refinement region (T.88 6.3.5). Each row is a unit
/// of work.
pub(crate) fn refine(
    d: &mut Arith,
    cx: &mut [Context],
    r: &Refinement,
    budget: &mut Budget,
) -> Result<Bitmap> {
    let mut b = Bitmap::new(r.width, r.height, budget)?;
    // The context of SLTP: the pixel of the reference alone.
    let sltp = if r.template == 0 { 0x0020 } else { 0x0008 };
    let mut ltp = 0;
    for y in 0..r.height {
        budget.work(1)?;
        if r.tpgron {
            ltp ^= d.decode(&mut cx[sltp])?;
        }
        for x in 0..r.width {
            let (xi, yi) = (x as i64, y as i64);
            let pixel = match (ltp, typical(r.reference, xi - r.dx, yi - r.dy)) {
                (1, Some(v)) => v,
                _ => d.decode(&mut cx[refinement_context(r, &b, xi, yi)])?,
            };
            if pixel == 1 {
                b.set(x, y, 1);
            }
        }
    }
    Ok(b)
}

/// The contexts of an integer decoding procedure (T.88 A.2).
pub(crate) struct Int(Vec<Context>);

impl Int {
    pub(crate) fn new() -> Int {
        Int(vec![Context::default(); 512])
    }

    fn bit(&mut self, d: &mut Arith, prev: &mut usize) -> Result<u8> {
        let bit = d.decode(&mut self.0[*prev])?;
        let next = *prev << 1 | usize::from(bit);
        *prev = if *prev < 256 {
            next
        } else {
            (next & 511) | 256
        };
        Ok(bit)
    }

    fn bits(&mut self, d: &mut Arith, prev: &mut usize, n: u32) -> Result<i64> {
        (0..n).try_fold(0, |v, _| Ok(v << 1 | i64::from(self.bit(d, prev)?)))
    }

    /// The next integer, or `None` for the out-of-band value.
    pub(crate) fn decode(&mut self, d: &mut Arith) -> Result<Option<i64>> {
        let mut prev = 1;
        let sign = self.bit(d, &mut prev)?;
        let ranges = [(2, 0), (4, 4), (6, 20), (8, 84), (12, 340)];
        // The first range whose prefix bit is 0, or the last.
        let mut range = (32, 4436);
        for r in ranges {
            if self.bit(d, &mut prev)? == 0 {
                range = r;
                break;
            }
        }
        let (n, base) = range;
        let value = self.bits(d, &mut prev, n)? + base;
        Ok(match (sign, value) {
            (1, 0) => None,
            (1, v) => Some(-v),
            (_, v) => Some(v),
        })
    }
}

/// The contexts of the symbol ID decoding procedure (T.88 A.3) of codes
/// of `len` bits.
pub(crate) struct Id {
    len: u32,
    cx: Vec<Context>,
}

impl Id {
    pub(crate) fn new(len: u32) -> Id {
        Id {
            len,
            cx: vec![Context::default(); 1 << (len + 1)],
        }
    }

    pub(crate) fn decode(&mut self, d: &mut Arith) -> Result<usize> {
        let prev = (0..self.len).try_fold(1usize, |prev, _| {
            Ok(prev << 1 | usize::from(d.decode(&mut self.cx[prev])?))
        })?;
        Ok(prev - (1 << self.len))
    }
}
