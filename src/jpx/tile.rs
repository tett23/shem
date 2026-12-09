//! The tiles of a codestream: their partition into resolutions, bands,
//! precincts and code-blocks (T.800 Annex B), the packets (tier 2, T.800
//! B.9 and B.10) in every progression order, and the reconstruction of
//! the samples (docs/adr/0071).

use super::codestream::{Codestream, Global, Progression, Quantization, Style, Tile};
use super::dwt::{self, Rect, SAMPLE_BITS};
use super::t1::{self, Segment};
use super::{Plane, corrupt, too_large};
use crate::error::Result;

struct Block {
    rect: Rect,
    included: bool,
    lblock: u32,
    zero: u32,
    passes: u32,
    segments: Vec<Segment>,
}

struct TagTree {
    /// `(width, height, offset)` of each level, from the leaves.
    levels: Vec<(usize, usize, usize)>,
    value: Vec<u32>,
    low: Vec<u32>,
}

impl TagTree {
    fn new(mut w: usize, mut h: usize) -> TagTree {
        let mut levels = Vec::new();
        let mut offset = 0;
        if w * h > 0 {
            loop {
                levels.push((w, h, offset));
                offset += w * h;
                if w == 1 && h == 1 {
                    break;
                }
                w = w.div_ceil(2);
                h = h.div_ceil(2);
            }
        }
        TagTree {
            levels,
            value: vec![u32::MAX; offset],
            low: vec![0; offset],
        }
    }

    /// Whether the value of the leaf `(x, y)` is below `threshold`
    /// (T.800 B.10.2).
    fn decode(&mut self, bits: &mut Bits, x: usize, y: usize, threshold: u32) -> Option<bool> {
        let mut low = 0;
        let mut leaf = 0;
        for (l, &(w, _, offset)) in self.levels.iter().enumerate().rev() {
            let node = offset + (y >> l) * w + (x >> l);
            if low > self.low[node] {
                self.low[node] = low;
            } else {
                low = self.low[node];
            }
            while low < threshold && low < self.value[node] {
                if bits.bit()? == 1 {
                    self.value[node] = low;
                } else {
                    low += 1;
                }
            }
            self.low[node] = low;
            leaf = node;
        }
        Some(self.value[leaf] < threshold)
    }
}

/// The bits of packet headers, with the bit after each 0xFF stuffed.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u8,
    ct: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        if self.ct == 0 {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            self.ct = if self.buf == 0xFF { 7 } else { 8 };
            self.buf = b;
        }
        self.ct -= 1;
        Some(u32::from(self.buf >> self.ct) & 1)
    }

    fn bits(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |acc, _| Some(acc << 1 | self.bit()?))
    }

    /// The end of a header: past the stuffed byte after a 0xFF.
    fn align(&mut self) {
        if self.buf == 0xFF && self.pos < self.data.len() {
            self.pos += 1;
        }
        self.buf = 0;
        self.ct = 0;
    }
}

struct PrecinctBand {
    gw: usize,
    inclusion: TagTree,
    zero: TagTree,
    blocks: Vec<Block>,
}

struct Band {
    orient: u8,
    rect: Rect,
    xcb: u8,
    ycb: u8,
    /// The magnitude bit-planes `M_b` (T.800 E.1).
    mb: u32,
    step: (u8, u16),
    gain: u8,
}

struct Resolution {
    rect: Rect,
    ppx: u8,
    ppy: u8,
    pw: u64,
    ph: u64,
    bands: Vec<Band>,
    precincts: Vec<Vec<PrecinctBand>>,
}

struct Component {
    rect: Rect,
    dx: u64,
    dy: u64,
    precision: u8,
    style: Style,
    roi: u8,
    resolutions: Vec<Resolution>,
}

fn ceil_div(a: u64, b: u64) -> u64 {
    a.div_ceil(b)
}

fn ceil_shift(a: u64, n: u32) -> u64 {
    if n >= 64 {
        u64::from(a != 0)
    } else {
        a.div_ceil(1 << n)
    }
}

/// `ceil((a − o 2^(n−1)) / 2^n)` of a band (T.800 B-15), never below 0.
fn band_edge(a: u64, n: u32, o: u64) -> u64 {
    let half = (1u128 << (n - 1)) * u128::from(o);
    let a = u128::from(a);
    if a <= half {
        0
    } else {
        ((a - half).div_ceil(1u128 << n)) as u64
    }
}

fn component_style<'a>(cs: &'a Codestream, tile: &'a Tile, c: usize) -> &'a Style {
    tile.header.component_styles[c]
        .as_ref()
        .or(tile.header.style.as_ref())
        .or(cs.main.component_styles[c].as_ref())
        .or(cs.main.style.as_ref())
        .expect("the main header has a COD")
}

fn component_quantization<'a>(cs: &'a Codestream, tile: &'a Tile, c: usize) -> &'a Quantization {
    tile.header.component_quantizations[c]
        .as_ref()
        .or(tile.header.quantization.as_ref())
        .or(cs.main.component_quantizations[c].as_ref())
        .or(cs.main.quantization.as_ref())
        .expect("the main header has a QCD")
}

/// The partition of tile `t`, counting its code-blocks and precincts
/// into `budget`.
fn layout(cs: &Codestream, t: usize, budget: &mut u64) -> Result<(Rect, Vec<Component>)> {
    let size = &cs.size;
    let tile = &cs.tiles[t];
    let (p, q) = (t as u64 % size.tiles_x(), t as u64 / size.tiles_x());
    let rect = Rect {
        x0: (size.tx0 + p * size.tw).max(size.x0),
        y0: (size.ty0 + q * size.th).max(size.y0),
        x1: (size.tx0 + (p + 1) * size.tw).min(size.x1),
        y1: (size.ty0 + (q + 1) * size.th).min(size.y1),
    };
    let components = size
        .components
        .iter()
        .enumerate()
        .map(|(c, comp)| {
            let style = component_style(cs, tile, c).clone();
            let quant = component_quantization(cs, tile, c);
            let roi = tile.header.roi[c].or(cs.main.roi[c]).unwrap_or(0);
            let tc = Rect {
                x0: ceil_div(rect.x0, comp.dx),
                y0: ceil_div(rect.y0, comp.dy),
                x1: ceil_div(rect.x1, comp.dx),
                y1: ceil_div(rect.y1, comp.dy),
            };
            let levels = style.levels;
            let resolutions = (0..=levels)
                .map(|r| {
                    let level = u32::from(levels - r);
                    let rr = Rect {
                        x0: ceil_shift(tc.x0, level),
                        y0: ceil_shift(tc.y0, level),
                        x1: ceil_shift(tc.x1, level),
                        y1: ceil_shift(tc.y1, level),
                    };
                    let (ppx, ppy) = style.precincts[usize::from(r)];
                    let empty = rr.x0 == rr.x1 || rr.y0 == rr.y1;
                    let (pw, ph) = if empty {
                        (0, 0)
                    } else {
                        (
                            ceil_shift(rr.x1, ppx.into()) - (rr.x0 >> ppx),
                            ceil_shift(rr.y1, ppy.into()) - (rr.y0 >> ppy),
                        )
                    };
                    let shrink = u8::from(r > 0);
                    let xcb = style.xcb.min(ppx - shrink);
                    let ycb = style.ycb.min(ppy - shrink);
                    let orients: &[(u8, u64, u64)] = if r == 0 {
                        &[(0, 0, 0)]
                    } else {
                        &[(1, 1, 0), (2, 0, 1), (3, 1, 1)]
                    };
                    let bands = orients
                        .iter()
                        .map(|&(orient, xo, yo)| {
                            let (nb, rect) = if r == 0 {
                                (levels, rr)
                            } else {
                                let nb = u32::from(levels - r + 1);
                                (
                                    nb as u8,
                                    Rect {
                                        x0: band_edge(tc.x0, nb, xo),
                                        y0: band_edge(tc.y0, nb, yo),
                                        x1: band_edge(tc.x1, nb, xo),
                                        y1: band_edge(tc.y1, nb, yo),
                                    },
                                )
                            };
                            let index = if r == 0 {
                                0
                            } else {
                                3 * (usize::from(r) - 1) + usize::from(orient)
                            };
                            let step = quant.step(index, nb, levels)?;
                            let mb = (u32::from(quant.guard) + u32::from(step.0)).saturating_sub(1);
                            Ok(Band {
                                orient,
                                rect,
                                xcb,
                                ycb,
                                mb,
                                step,
                                gain: [0, 1, 1, 2][usize::from(orient)],
                            })
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let count = pw * ph;
                    if count > *budget {
                        return Err(too_large());
                    }
                    *budget -= count;
                    let precincts = (0..count)
                        .map(|k| {
                            let (i, j) = (k % pw.max(1), k / pw.max(1));
                            bands
                                .iter()
                                .map(|band| {
                                    let (sx, sy) =
                                        (u32::from(ppx - shrink), u32::from(ppy - shrink));
                                    let px0 = ((rr.x0 >> ppx) + i) << sx;
                                    let py0 = ((rr.y0 >> ppy) + j) << sy;
                                    let pr = Rect {
                                        x0: px0.max(band.rect.x0),
                                        y0: py0.max(band.rect.y0),
                                        x1: (px0 + (1 << sx)).min(band.rect.x1),
                                        y1: (py0 + (1 << sy)).min(band.rect.y1),
                                    };
                                    let (gw, gh) = if pr.x0 >= pr.x1 || pr.y0 >= pr.y1 {
                                        (0, 0)
                                    } else {
                                        (
                                            (ceil_shift(pr.x1, band.xcb.into())
                                                - (pr.x0 >> band.xcb))
                                                as usize,
                                            (ceil_shift(pr.y1, band.ycb.into())
                                                - (pr.y0 >> band.ycb))
                                                as usize,
                                        )
                                    };
                                    let n = (gw * gh) as u64;
                                    if n > *budget {
                                        return Err(too_large());
                                    }
                                    *budget -= n;
                                    let blocks = (0..gh)
                                        .flat_map(|by| (0..gw).map(move |bx| (bx, by)))
                                        .map(|(bx, by)| {
                                            let cx0 = ((pr.x0 >> band.xcb) + bx as u64) << band.xcb;
                                            let cy0 = ((pr.y0 >> band.ycb) + by as u64) << band.ycb;
                                            Block {
                                                rect: Rect {
                                                    x0: cx0.max(pr.x0),
                                                    y0: cy0.max(pr.y0),
                                                    x1: (cx0 + (1 << band.xcb)).min(pr.x1),
                                                    y1: (cy0 + (1 << band.ycb)).min(pr.y1),
                                                },
                                                included: false,
                                                lblock: 3,
                                                zero: 0,
                                                passes: 0,
                                                segments: Vec::new(),
                                            }
                                        })
                                        .collect();
                                    Ok(PrecinctBand {
                                        gw,
                                        inclusion: TagTree::new(gw, gh),
                                        zero: TagTree::new(gw, gh),
                                        blocks,
                                    })
                                })
                                .collect::<Result<Vec<_>>>()
                        })
                        .collect::<Result<Vec<_>>>()?;
                    Ok(Resolution {
                        rect: rr,
                        ppx,
                        ppy,
                        pw,
                        ph,
                        bands,
                        precincts,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Component {
                rect: tc,
                dx: comp.dx,
                dy: comp.dy,
                precision: comp.precision,
                style,
                roi,
                resolutions,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((rect, components))
}

/// The number of coding passes (T.800 Table B.4).
fn passes(bits: &mut Bits) -> Option<u32> {
    if bits.bit()? == 0 {
        return Some(1);
    }
    if bits.bit()? == 0 {
        return Some(2);
    }
    match bits.bits(2)? {
        3 => match bits.bits(5)? {
            31 => Some(37 + bits.bits(7)?),
            v => Some(6 + v),
        },
        v => Some(3 + v),
    }
}

/// Decodes the packet of layer `layer` of precinct `p` of resolution `r`
/// of `comp`. The header is read from `header`, the body from `body` at
/// `*pos`. `None` when the data ends.
fn packet(
    comp: &mut Component,
    (r, p, layer): (usize, usize, u32),
    header: &mut Bits,
    inline: bool,
    body: &[u8],
    pos: &mut usize,
    eph: bool,
) -> Option<()> {
    let style = comp.style.block_style;
    let res = &mut comp.resolutions[r];
    let precinct = &mut res.precincts[p];
    // The blocks with new passes: precinct band, block, and the passes and
    // lengths of their segments.
    type Pending = (usize, usize, Vec<(u32, usize)>);
    let mut pending: Vec<Pending> = Vec::new();
    if header.bit()? == 1 {
        for (b, pb) in precinct.iter_mut().enumerate() {
            for k in 0..pb.blocks.len() {
                let (x, y) = (k % pb.gw, k / pb.gw);
                let block = &mut pb.blocks[k];
                let included = if block.included {
                    header.bit()? == 1
                } else {
                    pb.inclusion.decode(header, x, y, layer + 1)?
                };
                if !included {
                    continue;
                }
                if !block.included {
                    let mut t = 1;
                    while !pb.zero.decode(header, x, y, t)? {
                        t += 1;
                        if t > 64 {
                            return None;
                        }
                    }
                    block.zero = t - 1;
                    block.included = true;
                }
                let n = passes(header)?;
                while header.bit()? == 1 {
                    block.lblock += 1;
                    if block.lblock > 32 {
                        return None;
                    }
                }
                let mut chunks = Vec::new();
                let (start, end) = (block.passes, block.passes + n);
                let mut k0 = start;
                while k0 < end {
                    let mut j = k0;
                    while j + 1 < end && !t1::terminates(j, style) {
                        j += 1;
                    }
                    let count = j - k0 + 1;
                    let bits = block.lblock + (31 - count.leading_zeros());
                    if bits > 32 {
                        return None;
                    }
                    chunks.push((count, header.bits(bits)? as usize));
                    k0 = j + 1;
                }
                pending.push((b, k, chunks));
            }
        }
    }
    header.align();
    if eph && header.data.get(header.pos..header.pos + 2) == Some(&[0xFF, 0x92]) {
        header.pos += 2;
    }
    if inline {
        *pos = header.pos;
    }
    let mut ended = false;
    for (b, k, chunks) in pending {
        let block = &mut precinct[b].blocks[k];
        for (count, length) in chunks {
            let start = (*pos).min(body.len());
            let end = pos.saturating_add(length).min(body.len());
            ended |= end - start < length;
            *pos = end;
            let continues = block.passes > 0 && !t1::terminates(block.passes - 1, style);
            if !continues {
                block.segments.push(Segment {
                    data: Vec::new(),
                    passes: 0,
                    raw: t1::is_raw(block.passes, style),
                });
            }
            let segment = block.segments.last_mut().expect("a segment was pushed");
            segment.data.extend_from_slice(&body[start..end]);
            segment.passes += count;
            block.passes += count;
        }
    }
    if ended { None } else { Some(()) }
}

/// A packet to decode: component, resolution, precinct, layer.
type Visit<'a> = dyn FnMut(usize, usize, usize, u32) -> Option<()> + 'a;

/// The resolution geometry used by the progression orders.
struct Grid {
    dx: u64,
    dy: u64,
    levels: usize,
    res: Vec<(Rect, u8, u8, u64, u64)>,
}

/// Visits the packets of a tile in the order of `volumes` (T.800 B.12),
/// each packet once, until `visit` returns `None`.
fn progress(tile: Rect, grids: &[Grid], volumes: &[Progression], layers: u32, visit: &mut Visit) {
    let mut next: Vec<Vec<Vec<u32>>> = grids
        .iter()
        .map(|g| {
            g.res
                .iter()
                .map(|&(_, _, _, pw, ph)| vec![0; (pw * ph) as usize])
                .collect()
        })
        .collect();
    let mut emit = |c: usize, r: usize, p: usize, l: u32| -> Option<()> {
        let n = &mut next[c][r][p];
        if *n != l {
            return Some(());
        }
        *n += 1;
        visit(c, r, p, l)
    };
    let count = grids.len();
    for v in volumes {
        let lye = u32::from(v.lye).min(layers);
        let (cs, ce) = (usize::from(v.cs), usize::from(v.ce).min(count));
        let (rs, re) = (usize::from(v.rs), usize::from(v.re));
        let precincts = |c: usize, r: usize| -> u64 {
            grids[c].res.get(r).map_or(0, |&(_, _, _, pw, ph)| pw * ph)
        };
        let max_r = grids
            .iter()
            .map(|g| g.levels + 1)
            .max()
            .unwrap_or(0)
            .min(re);
        let result = match v.order {
            0 => (0..lye).try_for_each(|l| {
                (rs..max_r).try_for_each(|r| {
                    (cs..ce).try_for_each(|c| {
                        (0..precincts(c, r)).try_for_each(|p| emit(c, r, p as usize, l))
                    })
                })
            }),
            1 => (rs..max_r).try_for_each(|r| {
                (0..lye).try_for_each(|l| {
                    (cs..ce).try_for_each(|c| {
                        (0..precincts(c, r)).try_for_each(|p| emit(c, r, p as usize, l))
                    })
                })
            }),
            order => {
                let (ys, xs) = positions(tile, grids, cs..ce, rs..max_r);
                let at = |c: usize, r: usize, x: u64, y: u64| -> Option<usize> {
                    let g = &grids[c];
                    let &(rect, ppx, ppy, pw, ph) = g.res.get(r)?;
                    if pw == 0 || ph == 0 {
                        return None;
                    }
                    let level = (g.levels - r) as u32;
                    let (rpx, rpy) = (u32::from(ppx) + level, u32::from(ppy) + level);
                    let ok_y = y.is_multiple_of(g.dy << rpy)
                        || (y == tile.y0 && !(rect.y0 << level).is_multiple_of(1 << rpy));
                    let ok_x = x.is_multiple_of(g.dx << rpx)
                        || (x == tile.x0 && !(rect.x0 << level).is_multiple_of(1 << rpx));
                    if !ok_x || !ok_y {
                        return None;
                    }
                    let i = (ceil_div(x, g.dx << level) >> ppx) - (rect.x0 >> ppx);
                    let j = (ceil_div(y, g.dy << level) >> ppy) - (rect.y0 >> ppy);
                    let k = i + j * pw;
                    (i < pw && j < ph).then_some(k as usize)
                };
                let mut each = |c: usize, r: usize, x: u64, y: u64| -> Option<()> {
                    match at(c, r, x, y) {
                        Some(p) => (0..lye).try_for_each(|l| emit(c, r, p, l)),
                        None => Some(()),
                    }
                };
                match order {
                    2 => (rs..max_r).try_for_each(|r| {
                        ys.iter().try_for_each(|&y| {
                            xs.iter()
                                .try_for_each(|&x| (cs..ce).try_for_each(|c| each(c, r, x, y)))
                        })
                    }),
                    3 => ys.iter().try_for_each(|&y| {
                        xs.iter().try_for_each(|&x| {
                            (cs..ce)
                                .try_for_each(|c| (rs..max_r).try_for_each(|r| each(c, r, x, y)))
                        })
                    }),
                    _ => (cs..ce).try_for_each(|c| {
                        ys.iter().try_for_each(|&y| {
                            xs.iter()
                                .try_for_each(|&x| (rs..max_r).try_for_each(|r| each(c, r, x, y)))
                        })
                    }),
                }
            }
        };
        if result.is_none() {
            return;
        }
    }
}

/// The coordinates of the reference grid where a precinct of some
/// component and resolution starts, sorted.
fn positions(
    tile: Rect,
    grids: &[Grid],
    cs: std::ops::Range<usize>,
    rs: std::ops::Range<usize>,
) -> (Vec<u64>, Vec<u64>) {
    let mut ys = vec![tile.y0];
    let mut xs = vec![tile.x0];
    for g in &grids[cs] {
        for r in rs.clone() {
            let Some(&(_, ppx, ppy, pw, ph)) = g.res.get(r) else {
                continue;
            };
            if pw == 0 || ph == 0 {
                continue;
            }
            let level = (g.levels - r) as u32;
            let sx = g.dx << (u32::from(ppx) + level);
            let sy = g.dy << (u32::from(ppy) + level);
            let mut x = ceil_div(tile.x0, sx) * sx;
            while x < tile.x1 {
                xs.push(x);
                x += sx;
            }
            let mut y = ceil_div(tile.y0, sy) * sy;
            while y < tile.y1 {
                ys.push(y);
                y += sy;
            }
        }
    }
    ys.sort_unstable();
    ys.dedup();
    xs.sort_unstable();
    xs.dedup();
    (ys, xs)
}

/// The coefficient of a code-block value `v` (with one bit of fraction)
/// of `band`: an integer for the 5/3, Q16 for the 9/7.
fn coefficient(v: i32, band: &Band, precision: u8, roi: u8, reversible: bool) -> i64 {
    let mut mag = i64::from(v.unsigned_abs());
    if roi > 0 && roi < 31 && (mag >> 1) >= 1 << roi {
        mag >>= roi;
    }
    let value = if reversible {
        mag >> 1
    } else {
        let (e, m) = band.step;
        let shift =
            i32::from(precision) + i32::from(band.gain) - i32::from(e) + SAMPLE_BITS as i32 - 12;
        let p = i128::from(mag) * (2048 + i128::from(m));
        let q = if shift >= 0 {
            p << shift.min(60)
        } else if shift > -100 {
            (p + (1 << (-shift - 1))) >> -shift
        } else {
            0
        };
        q.clamp(-(1 << 40), 1 << 40) as i64
    };
    if v < 0 { -value } else { value }
}

/// The samples of a tile-component: the code-blocks decoded, dequantized
/// and transformed.
fn reconstruct(comp: &Component) -> Vec<i64> {
    let reversible = comp.style.reversible;
    let bands: Vec<Vec<Vec<i64>>> = comp
        .resolutions
        .iter()
        .map(|res| {
            res.bands
                .iter()
                .enumerate()
                .map(|(b, band)| {
                    let (w, h) = (band.rect.width(), band.rect.height());
                    let mut out = vec![0i64; w * h];
                    res.precincts.iter().for_each(|precinct| {
                        precinct[b].blocks.iter().for_each(|block| {
                            if block.segments.is_empty() {
                                return;
                            }
                            let planes = (band.mb + u32::from(comp.roi)).saturating_sub(block.zero);
                            let (bw, bh) = (block.rect.width(), block.rect.height());
                            let values = t1::decode(
                                bw,
                                bh,
                                band.orient,
                                planes,
                                comp.style.block_style,
                                &block.segments,
                            );
                            values.iter().enumerate().for_each(|(n, &v)| {
                                let x = block.rect.x0 - band.rect.x0 + (n % bw) as u64;
                                let y = block.rect.y0 - band.rect.y0 + (n / bw) as u64;
                                out[y as usize * w + x as usize] =
                                    coefficient(v, band, comp.precision, comp.roi, reversible);
                            });
                        })
                    });
                    out
                })
                .collect()
        })
        .collect();
    let mut bands = bands.into_iter();
    let mut ll = bands.next().and_then(|mut b| b.pop()).unwrap_or_default();
    comp.resolutions[1..]
        .iter()
        .zip(bands)
        .for_each(|(res, b)| {
            ll = dwt::two_d(res.rect, &ll, &b[0], &b[1], &b[2], reversible);
        });
    ll
}

/// Decodes tile `t` into `planes`.
pub(super) fn decode(
    cs: &Codestream,
    t: usize,
    budget: &mut u64,
    planes: &mut [Plane],
) -> Result<()> {
    let (rect, mut comps) = layout(cs, t, budget)?;
    let tile = &cs.tiles[t];
    let global: Global = tile.header.global.or(cs.main.global).expect("a COD");
    let grids: Vec<Grid> = comps
        .iter()
        .map(|c| Grid {
            dx: c.dx,
            dy: c.dy,
            levels: c.resolutions.len() - 1,
            res: c
                .resolutions
                .iter()
                .map(|r| (r.rect, r.ppx, r.ppy, r.pw, r.ph))
                .collect(),
        })
        .collect();
    let volumes = if !tile.header.progressions.is_empty() {
        tile.header.progressions.clone()
    } else if !cs.main.progressions.is_empty() {
        cs.main.progressions.clone()
    } else {
        vec![Progression {
            rs: 0,
            cs: 0,
            lye: global.layers,
            re: 255,
            ce: u16::MAX,
            order: global.progression,
        }]
    };
    let body = tile.data.as_slice();
    let mut pos = 0usize;
    let mut packed = tile.packed.as_ref().map(|d| Bits {
        data: d.as_slice(),
        pos: 0,
        buf: 0,
        ct: 0,
    });
    progress(
        rect,
        &grids,
        &volumes,
        u32::from(global.layers),
        &mut |c, r, p, l| {
            if global.sop && body.get(pos..pos + 2) == Some(&[0xFF, 0x91]) {
                pos += 6;
            }
            match packed.as_mut() {
                Some(bits) => packet(
                    &mut comps[c],
                    (r, p, l),
                    bits,
                    false,
                    body,
                    &mut pos,
                    global.eph,
                ),
                None => {
                    if pos >= body.len() {
                        return None;
                    }
                    let mut bits = Bits {
                        data: body,
                        pos,
                        buf: 0,
                        ct: 0,
                    };
                    packet(
                        &mut comps[c],
                        (r, p, l),
                        &mut bits,
                        true,
                        body,
                        &mut pos,
                        global.eph,
                    )
                }
            }
        },
    );
    let mut samples: Vec<Vec<i64>> = comps.iter().map(reconstruct).collect();
    let irreversible_bits = |c: &Component| {
        if c.style.reversible { 0 } else { SAMPLE_BITS }
    };
    if global.mct && comps.len() >= 3 {
        if comps[1].rect != comps[0].rect || comps[2].rect != comps[0].rect {
            return Err(corrupt("component transform of components of other sizes"));
        }
        let reversible = comps[0].style.reversible;
        let (first, rest) = samples.split_at_mut(1);
        let (second, third) = rest.split_at_mut(1);
        first[0]
            .iter_mut()
            .zip(second[0].iter_mut())
            .zip(third[0].iter_mut())
            .for_each(|((y0, y1), y2)| {
                let (r, g, b) = if reversible {
                    let g = *y0 - ((*y1 + *y2) >> 2);
                    (*y2 + g, g, *y1 + g)
                } else {
                    let m = |c: i64, v: i64| (c * v + (1 << 15)) >> 16;
                    (
                        *y0 + m(91_881, *y2),
                        *y0 - m(22_553, *y1) - m(46_802, *y2),
                        *y0 + m(116_130, *y1),
                    )
                };
                (*y0, *y1, *y2) = (r, g, b);
            });
    }
    comps
        .iter()
        .zip(samples)
        .zip(planes.iter_mut())
        .for_each(|((comp, values), plane)| {
            let frac = irreversible_bits(comp);
            let top = (1i64 << comp.precision) - 1;
            let shift = 1i64 << (comp.precision - 1);
            let w = comp.rect.width();
            values.chunks(w.max(1)).enumerate().for_each(|(j, row)| {
                let y = (comp.rect.y0 - plane.y0) as usize + j;
                let x = (comp.rect.x0 - plane.x0) as usize;
                let out = &mut plane.samples[y * plane.width + x..][..row.len()];
                row.iter().zip(out.iter_mut()).for_each(|(&v, o)| {
                    let v = if frac > 0 {
                        (v + (1 << (frac - 1))) >> frac
                    } else {
                        v
                    };
                    *o = (v + shift).clamp(0, top) as u16;
                });
            });
        });
    Ok(())
}
