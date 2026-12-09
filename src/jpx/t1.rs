//! The decoding of a code-block (EBCOT tier 1, ITU-T T.800 Annex D): the
//! significance propagation, magnitude refinement and cleanup passes over
//! the bit-planes, by the MQ-coder or raw (docs/adr/0071).
//!
//! The coefficients come out as magnitudes with one more bit below the
//! last plane, the reconstruction at the middle of the last interval
//! (OpenJPEG's convention): a coefficient significant at plane `q` is
//! `3 × 2^q`, and each refinement adds or removes `2^q`.

use crate::mq::{Context, Decoder};

/// The code-block style bits of COD's SPcod (T.800 Table A.19).
pub(super) const BYPASS: u8 = 0x01;
pub(super) const RESET: u8 = 0x02;
pub(super) const TERMALL: u8 = 0x04;
pub(super) const VSC: u8 = 0x08;
pub(super) const SEGMARK: u8 = 0x20;

const SIG: u8 = 1;
const NEG: u8 = 2;
const VISIT: u8 = 4;
const REFINED: u8 = 8;

// The bits of a sample's neighbours: significant, and negative for the
// four nearest.
const NW: u16 = 1;
const N: u16 = 2;
const NE: u16 = 4;
const W: u16 = 8;
const E: u16 = 16;
const SW: u16 = 32;
const S: u16 = 64;
const SE: u16 = 128;
const W_NEG: u16 = 256;
const E_NEG: u16 = 512;
const N_NEG: u16 = 1024;
const S_NEG: u16 = 2048;
const BELOW: u16 = SW | S | SE | S_NEG;

const RL: usize = 17;
const UNI: usize = 18;

/// A segment of coded data and the passes it holds.
#[derive(Debug, Default, Clone)]
pub(super) struct Segment {
    pub data: Vec<u8>,
    pub passes: u32,
    pub raw: bool,
}

/// Whether a segment ends after pass `k` (T.800 D.4.1 and Table D.9).
pub(super) fn terminates(k: u32, style: u8) -> bool {
    style & TERMALL != 0 || (style & BYPASS != 0 && k >= 9 && k % 3 != 1)
}

/// Whether pass `k` is coded raw.
pub(super) fn is_raw(k: u32, style: u8) -> bool {
    style & BYPASS != 0 && k >= 10 && !k.is_multiple_of(3)
}

/// The raw decoder of the bypass passes (T.800 D.6).
struct Raw<'a> {
    data: &'a [u8],
    pos: usize,
    c: u8,
    ct: u32,
}

impl Raw<'_> {
    fn bit(&mut self) -> u8 {
        if self.ct == 0 {
            let next = self.data.get(self.pos).copied().unwrap_or(0xFF);
            if self.c == 0xFF {
                if next > 0x8F {
                    self.ct = 8;
                } else {
                    self.c = next;
                    self.pos += 1;
                    self.ct = 7;
                }
            } else {
                self.c = next;
                self.pos += 1;
                self.ct = 8;
            }
        }
        self.ct -= 1;
        (self.c >> self.ct) & 1
    }
}

enum Coder<'a> {
    Mq(Decoder<'a>),
    Raw(Raw<'a>),
}

/// The zero coding context of `(h, v, d)` for the orientation (T.800
/// Table D.1): 0 LL, 1 HL, 2 LH, 3 HH.
fn zero_context(orient: u8, h: u8, v: u8, d: u8) -> usize {
    let (h, v) = if orient == 1 { (v, h) } else { (h, v) };
    if orient == 3 {
        let hv = h + v;
        return match (d, hv) {
            (3.., _) => 8,
            (2, 1..) => 7,
            (2, 0) => 6,
            (1, 2..) => 5,
            (1, 1) => 4,
            (1, 0) => 3,
            (0, 2..) => 2,
            (0, 1) => 1,
            _ => 0,
        };
    }
    match (h, v, d) {
        (2, _, _) => 8,
        (1, 1.., _) => 7,
        (1, 0, 1..) => 6,
        (1, 0, 0) => 5,
        (0, 2, _) => 4,
        (0, 1, _) => 3,
        (0, 0, 2..) => 2,
        (0, 0, 1) => 1,
        _ => 0,
    }
}

/// The initial contexts (T.800 Table D.7).
fn initial_contexts() -> [Context; 19] {
    let mut cx = [Context::new(0); 19];
    cx[0] = Context::new(4);
    cx[RL] = Context::new(3);
    cx[UNI] = Context::new(46);
    cx
}

struct Block {
    w: usize,
    h: usize,
    stride: usize,
    flags: Vec<u8>,
    /// The significance of the eight neighbours and the signs of the four
    /// nearest, kept up to date as samples become significant.
    near: Vec<u16>,
    data: Vec<i32>,
    vsc: bool,
    /// The zero coding context of each pattern of the eight neighbours.
    zc: [u8; 256],
    cx: [Context; 19],
}

impl Block {
    fn at(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.stride + x + 1
    }

    /// Whether the row below `y` counts as a neighbour: not across a
    /// stripe with the vertically causal context.
    fn below(&self, y: usize) -> bool {
        !(self.vsc && y % 4 == 3)
    }

    /// The neighbours of `(x, y)`, without the row below across a stripe
    /// with the vertically causal context.
    fn near(&self, x: usize, y: usize) -> u16 {
        let n = self.near[self.at(x, y)];
        if self.below(y) { n } else { n & !BELOW }
    }

    fn zc(&self, x: usize, y: usize) -> usize {
        usize::from(self.zc[usize::from(self.near(x, y) as u8)])
    }

    /// The sign context and the bit to flip (T.800 Table D.3).
    fn sc(&self, x: usize, y: usize) -> (usize, u8) {
        let n = self.near(x, y);
        let one = |sig: u16, neg: u16| -> i32 {
            match (n & sig != 0, n & neg != 0) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => -1,
            }
        };
        let h = (one(W, W_NEG) + one(E, E_NEG)).clamp(-1, 1);
        let v = (one(N, N_NEG) + one(S, S_NEG)).clamp(-1, 1);
        match (h, v) {
            (1, 1) => (13, 0),
            (1, 0) => (12, 0),
            (1, -1) => (11, 0),
            (0, 1) => (10, 0),
            (0, 0) => (9, 0),
            (0, -1) => (10, 1),
            (-1, 1) => (11, 1),
            (-1, 0) => (12, 1),
            _ => (13, 1),
        }
    }

    fn decode(&mut self, coder: &mut Coder, ctx: usize) -> u8 {
        match coder {
            Coder::Mq(d) => d.decode(&mut self.cx[ctx]),
            Coder::Raw(r) => r.bit(),
        }
    }

    /// Decodes the sign of `(x, y)` and makes it significant at `plane`.
    fn significant(&mut self, coder: &mut Coder, x: usize, y: usize, plane: u32) {
        let negative = match coder {
            Coder::Raw(r) => r.bit(),
            Coder::Mq(d) => {
                let (ctx, flip) = self.sc(x, y);
                d.decode(&mut self.cx[ctx]) ^ flip
            }
        };
        let i = self.at(x, y);
        self.flags[i] |= SIG | if negative == 1 { NEG } else { 0 };
        let s = self.stride;
        let neg = |bit: u16| if negative == 1 { bit } else { 0 };
        self.near[i - s - 1] |= SE;
        self.near[i - s] |= S | neg(S_NEG);
        self.near[i - s + 1] |= SW;
        self.near[i - 1] |= E | neg(E_NEG);
        self.near[i + 1] |= W | neg(W_NEG);
        self.near[i + s - 1] |= NE;
        self.near[i + s] |= N | neg(N_NEG);
        self.near[i + s + 1] |= NW;
        self.data[y * self.w + x] = 3 << plane;
    }

    fn stripes(&self) -> impl Iterator<Item = (usize, usize, usize)> + use<> {
        let (w, h) = (self.w, self.h);
        (0..h)
            .step_by(4)
            .flat_map(move |y0| (0..w).map(move |x| (y0, x, (y0 + 4).min(h))))
    }

    fn propagation(&mut self, coder: &mut Coder, plane: u32) {
        self.stripes().for_each(|(y0, x, y1)| {
            (y0..y1).for_each(|y| {
                let i = self.at(x, y);
                if self.flags[i] & SIG != 0 {
                    return;
                }
                let ctx = self.zc(x, y);
                if ctx == 0 {
                    return;
                }
                self.flags[i] |= VISIT;
                if self.decode(coder, ctx) == 1 {
                    self.significant(coder, x, y, plane);
                }
            })
        });
    }

    fn refinement(&mut self, coder: &mut Coder, plane: u32) {
        self.stripes().for_each(|(y0, x, y1)| {
            (y0..y1).for_each(|y| {
                let i = self.at(x, y);
                if self.flags[i] & (SIG | VISIT) != SIG {
                    return;
                }
                let ctx = if self.flags[i] & REFINED != 0 {
                    16
                } else {
                    if self.near(x, y) & 0xFF == 0 { 14 } else { 15 }
                };
                let bit = self.decode(coder, ctx);
                self.flags[i] |= REFINED;
                let v = &mut self.data[y * self.w + x];
                if bit == 1 {
                    *v += 1 << plane;
                } else {
                    *v -= 1 << plane;
                }
            })
        });
    }

    fn cleanup(&mut self, coder: &mut Coder, plane: u32) {
        self.stripes().for_each(|(y0, x, y1)| {
            let mut start = y0;
            if y1 - y0 == 4
                && (y0..y1)
                    .all(|y| self.flags[self.at(x, y)] & (SIG | VISIT) == 0 && self.zc(x, y) == 0)
            {
                if self.decode(coder, RL) == 0 {
                    return;
                }
                let r = usize::from(self.decode(coder, UNI)) << 1
                    | usize::from(self.decode(coder, UNI));
                self.significant(coder, x, y0 + r, plane);
                start = y0 + r + 1;
            }
            (start..y1).for_each(|y| {
                let i = self.at(x, y);
                if self.flags[i] & (SIG | VISIT) != 0 {
                    return;
                }
                let ctx = self.zc(x, y);
                if self.decode(coder, ctx) == 1 {
                    self.significant(coder, x, y, plane);
                }
            });
        });
        self.flags.iter_mut().for_each(|f| *f &= !VISIT);
    }
}

/// Decodes a `w × h` code-block of orientation `orient` (0 LL, 1 HL, 2
/// LH, 3 HH) whose first pass is the cleanup of plane `planes − 1`, from
/// its segments. The values are the signed coefficients with one bit of
/// fraction, row by row.
pub(super) fn decode(
    w: usize,
    h: usize,
    orient: u8,
    planes: u32,
    style: u8,
    segments: &[Segment],
) -> Vec<i32> {
    let mut block = Block {
        w,
        h,
        stride: w + 2,
        flags: vec![0; (w + 2) * (h + 2)],
        near: vec![0; (w + 2) * (h + 2)],
        data: vec![0; w * h],
        zc: std::array::from_fn(|n| {
            let n = n as u16;
            let count = |bits: u16| (n & bits).count_ones() as u8;
            zero_context(orient, count(W | E), count(N | S), count(NW | NE | SW | SE)) as u8
        }),
        vsc: style & VSC != 0,
        cx: initial_contexts(),
    };
    let mut pass = 0u32;
    'segments: for segment in segments {
        let mut coder = if segment.raw {
            Coder::Raw(Raw {
                data: &segment.data,
                pos: 0,
                c: 0,
                ct: 0,
            })
        } else {
            Coder::Mq(Decoder::new(&segment.data))
        };
        for _ in 0..segment.passes {
            let Some(plane) = planes.checked_sub(1 + pass.div_ceil(3)) else {
                break 'segments;
            };
            if plane >= 30 {
                break 'segments;
            }
            match pass % 3 {
                0 => {
                    block.cleanup(&mut coder, plane);
                    if style & SEGMARK != 0 {
                        (0..4).for_each(|_| {
                            block.decode(&mut coder, UNI);
                        });
                    }
                }
                1 => block.propagation(&mut coder, plane),
                _ => block.refinement(&mut coder, plane),
            }
            if style & RESET != 0 {
                block.cx = initial_contexts();
            }
            pass += 1;
        }
    }
    let Block { flags, data, .. } = block;
    data.into_iter()
        .enumerate()
        .map(|(n, v)| {
            let i = (n / w + 1) * (w + 2) + n % w + 1;
            if flags[i] & NEG != 0 { -v } else { v }
        })
        .collect()
}
