//! The decoder against encoders of T.88 written here (docs/adr/0070): the
//! MQ-coder, the integer and symbol ID coders of Annex A, the generic and
//! refinement region coders, the Huffman coders of the standard tables,
//! and the segments that hold them. The ITU-T test data of T.88 is not
//! committed (its licence does not allow it), so the encoders stand in
//! for it, as the ADR allows.

use super::huffman::{Kind, Table, standard};
use super::*;
use crate::ccitt::tests::{Row, g4};
use crate::mq::TABLE;
use std::collections::BTreeMap;

const LIMIT: usize = 1 << 26;

// The MQ-coder's encoder (T.88 E.2, T.800 C.2).

#[derive(Clone, Copy, Default)]
struct Cx {
    index: u8,
    mps: u8,
}

struct Mq {
    a: u32,
    c: u32,
    ct: u32,
    /// The bytes, the first one a dummy before the data.
    out: Vec<u8>,
}

impl Mq {
    fn new() -> Mq {
        Mq {
            a: 0x8000,
            c: 0,
            ct: 12,
            out: vec![0],
        }
    }

    fn encode(&mut self, cx: &mut Cx, d: u8) {
        let (qe, nmps, nlps, switch) = TABLE[usize::from(cx.index)];
        self.a -= qe;
        if d == cx.mps {
            if self.a & 0x8000 == 0 {
                if self.a < qe {
                    self.a = qe;
                } else {
                    self.c += qe;
                }
                cx.index = nmps;
                self.renorm();
            } else {
                self.c += qe;
            }
        } else {
            if self.a < qe {
                self.c += qe;
            } else {
                self.a = qe;
            }
            if switch {
                cx.mps = 1 - cx.mps;
            }
            cx.index = nlps;
            self.renorm();
        }
    }

    fn renorm(&mut self) {
        loop {
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.ct == 0 {
                self.byte_out();
            }
            if self.a & 0x8000 != 0 {
                break;
            }
        }
    }

    fn byte_out(&mut self) {
        let last = self.out.len() - 1;
        if self.out[last] == 0xff {
            self.out.push((self.c >> 20) as u8);
            self.c &= 0xfffff;
            self.ct = 7;
        } else if self.c < 0x800_0000 {
            self.out.push((self.c >> 19) as u8);
            self.c &= 0x7ffff;
            self.ct = 8;
        } else {
            self.out[last] += 1;
            if self.out[last] == 0xff {
                self.c &= 0x7ff_ffff;
                self.out.push((self.c >> 20) as u8);
                self.c &= 0xfffff;
                self.ct = 7;
            } else {
                self.out.push((self.c >> 19) as u8);
                self.c &= 0x7ffff;
                self.ct = 8;
            }
        }
    }

    /// FLUSH, and the marker 0xFFAC that ends the data.
    fn finish(mut self) -> Vec<u8> {
        let temp = self.c + self.a;
        self.c |= 0xffff;
        if self.c >= temp {
            self.c -= 0x8000;
        }
        self.c <<= self.ct;
        self.byte_out();
        self.c <<= self.ct;
        self.byte_out();
        if self.out.last() == Some(&0xff) {
            self.out.pop();
        }
        self.out.extend([0xff, 0xac]);
        self.out.remove(0);
        self.out
    }
}

#[test]
fn the_encoder_writes_the_t88_test_sequence() {
    let bits: [u8; 32] = [
        0x00, 0x02, 0x00, 0x51, 0x00, 0x00, 0x00, 0xC0, 0x03, 0x52, 0x87, 0x2A, 0xAA, 0xAA, 0xAA,
        0xAA, 0x82, 0xC0, 0x20, 0x00, 0xFC, 0xD7, 0x9E, 0xF6, 0xBF, 0x7F, 0xED, 0x90, 0x4F, 0x46,
        0xA3, 0xBF,
    ];
    let mut mq = Mq::new();
    let mut cx = Cx::default();
    bits.iter()
        .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1))
        .for_each(|bit| mq.encode(&mut cx, bit));
    assert_eq!(
        mq.finish(),
        [
            0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D,
            0xBB, 0x86, 0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF,
            0xFF, 0xAC,
        ]
    );
}

// The coders of the arithmetic segments.

type Image = Vec<Row>;

fn pixel(image: &Image, x: i64, y: i64) -> usize {
    if x < 0 || y < 0 {
        return 0;
    }
    image
        .get(y as usize)
        .and_then(|row| row.get(x as usize))
        .map_or(0, |&b| usize::from(b))
}

/// The pixels of the generic templates (T.88 6.2.5.3), the first one the
/// least significant bit of the context.
fn template_pixels(template: u8, at: &[(i64, i64)]) -> Vec<(i64, i64)> {
    match template {
        0 => vec![
            (-1, 0),
            (-2, 0),
            (-3, 0),
            (-4, 0),
            at[0],
            (2, -1),
            (1, -1),
            (0, -1),
            (-1, -1),
            (-2, -1),
            at[1],
            at[2],
            (1, -2),
            (0, -2),
            (-1, -2),
            at[3],
        ],
        1 => vec![
            (-1, 0),
            (-2, 0),
            (-3, 0),
            at[0],
            (2, -1),
            (1, -1),
            (0, -1),
            (-1, -1),
            (-2, -1),
            (2, -2),
            (1, -2),
            (0, -2),
            (-1, -2),
        ],
        2 => vec![
            (-1, 0),
            (-2, 0),
            at[0],
            (1, -1),
            (0, -1),
            (-1, -1),
            (-2, -1),
            (1, -2),
            (0, -2),
            (-1, -2),
        ],
        _ => vec![
            (-1, 0),
            (-2, 0),
            (-3, 0),
            (-4, 0),
            at[0],
            (1, -1),
            (0, -1),
            (-1, -1),
            (-2, -1),
            (-3, -1),
        ],
    }
}

/// Offsets of pixels from the pixel coded.
type Pixels = Vec<(i64, i64)>;

/// The pixels of the refinement templates (T.88 6.3.5.3): of the image
/// and of the reference, the first one the most significant bit.
fn refinement_pixels(template: u8, at: &[(i64, i64)]) -> (Pixels, Pixels) {
    if template == 0 {
        (
            vec![(0, -1), (1, -1), (-1, 0), at[0]],
            vec![
                (0, -1),
                (1, -1),
                (-1, 0),
                (0, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
                at[1],
            ],
        )
    } else {
        (
            vec![(-1, -1), (0, -1), (1, -1), (-1, 0)],
            vec![(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1), (1, 1)],
        )
    }
}

/// The arithmetic coder of one segment: the MQ-coder and its contexts.
struct Enc {
    mq: Mq,
    ints: BTreeMap<&'static str, Vec<Cx>>,
    id: Vec<Cx>,
    gb: Vec<Cx>,
    gr: Vec<Cx>,
}

impl Enc {
    fn new() -> Enc {
        Enc {
            mq: Mq::new(),
            ints: BTreeMap::new(),
            id: vec![Cx::default(); 1 << 22],
            gb: vec![Cx::default(); 1 << 16],
            gr: vec![Cx::default(); 1 << 13],
        }
    }

    /// An integer, or the out-of-band value, in the context of the
    /// procedure `name` (T.88 A.2).
    fn int(&mut self, name: &'static str, value: Option<i64>) {
        let cx = self
            .ints
            .entry(name)
            .or_insert_with(|| vec![Cx::default(); 512]);
        let (sign, magnitude) = match value {
            None => (1, 0),
            Some(v) => (u8::from(v < 0), v.unsigned_abs()),
        };
        let (prefix, n, base): (&[u8], u32, u64) = match magnitude {
            0..=3 => (&[0], 2, 0),
            4..=19 => (&[1, 0], 4, 4),
            20..=83 => (&[1, 1, 0], 6, 20),
            84..=339 => (&[1, 1, 1, 0], 8, 84),
            340..=4435 => (&[1, 1, 1, 1, 0], 12, 340),
            _ => (&[1, 1, 1, 1, 1], 32, 4436),
        };
        let bits: Vec<u8> = std::iter::once(sign)
            .chain(prefix.iter().copied())
            .chain((0..n).rev().map(|i| ((magnitude - base) >> i & 1) as u8))
            .collect();
        let mut prev = 1usize;
        bits.into_iter().for_each(|b| {
            self.mq.encode(&mut cx[prev], b);
            prev = if prev < 256 {
                prev << 1 | usize::from(b)
            } else {
                ((prev << 1 | usize::from(b)) & 511) | 256
            };
        });
    }

    /// A symbol ID of `len` bits (T.88 A.3).
    fn id(&mut self, len: u32, id: usize) {
        let mut prev = 1usize;
        (0..len).rev().for_each(|i| {
            let b = (id >> i & 1) as u8;
            self.mq.encode(&mut self.id[prev], b);
            prev = prev << 1 | usize::from(b);
        });
    }

    /// The generic region coding (T.88 6.2) of `image`, the pixels of
    /// `skip` left out.
    fn generic(
        &mut self,
        image: &Image,
        template: u8,
        at: &[(i64, i64)],
        tpgdon: bool,
        skip: Option<&Image>,
    ) {
        let pixels = template_pixels(template, at);
        let sltp = [0x9b25, 0x0795, 0x00e5, 0x0195][usize::from(template)];
        let mut ltp = false;
        for (y, row) in image.iter().enumerate() {
            if tpgdon {
                let same = if y == 0 {
                    row.iter().all(|&b| !b)
                } else {
                    *row == image[y - 1]
                };
                self.mq.encode(&mut self.gb[sltp], u8::from(same != ltp));
                ltp = same;
                if ltp {
                    continue;
                }
            }
            for (x, &b) in row.iter().enumerate() {
                if skip.is_some_and(|s| s[y][x]) {
                    continue;
                }
                let cx = pixels.iter().enumerate().fold(0, |cx, (i, &(dx, dy))| {
                    cx | pixel(image, x as i64 + dx, y as i64 + dy) << i
                });
                self.mq.encode(&mut self.gb[cx], u8::from(b));
            }
        }
    }

    /// The generic refinement region coding (T.88 6.3) of `image` against
    /// `reference` at `(dx, dy)`.
    #[allow(clippy::too_many_arguments)]
    fn refine(
        &mut self,
        image: &Image,
        reference: &Image,
        dx: i64,
        dy: i64,
        template: u8,
        at: &[(i64, i64)],
        tpgron: bool,
    ) {
        let (coding, refs) = refinement_pixels(template, at);
        let sltp = [0x0020, 0x0008][usize::from(template)];
        let typical = |x: i64, y: i64| {
            let v = pixel(reference, x - dx, y - dy);
            (-1..=1)
                .all(|j| (-1..=1).all(|i| pixel(reference, x - dx + i, y - dy + j) == v))
                .then_some(v)
        };
        let mut ltp = false;
        for (y, row) in image.iter().enumerate() {
            let y = y as i64;
            if tpgron {
                let predicted = row
                    .iter()
                    .enumerate()
                    .all(|(x, &b)| typical(x as i64, y).is_none_or(|v| v == usize::from(b)));
                self.mq
                    .encode(&mut self.gr[sltp], u8::from(predicted != ltp));
                ltp = predicted;
            }
            for (x, &b) in row.iter().enumerate() {
                let x = x as i64;
                if ltp && typical(x, y).is_some() {
                    continue;
                }
                let cx = coding
                    .iter()
                    .map(|&(i, j)| pixel(image, x + i, y + j))
                    .chain(
                        refs.iter()
                            .map(|&(i, j)| pixel(reference, x - dx + i, y - dy + j)),
                    )
                    .fold(0, |cx, p| cx << 1 | p);
                self.mq.encode(&mut self.gr[cx], u8::from(b));
            }
        }
    }

    fn finish(self) -> Vec<u8> {
        self.mq.finish()
    }
}

// The Huffman coders.

#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, len: u8, code: u64) {
        (0..len)
            .rev()
            .for_each(|i| self.0.push((code >> i) & 1 == 1));
    }

    fn align(&mut self) {
        while !self.0.len().is_multiple_of(8) {
            self.0.push(false);
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u8, |b, (i, &bit)| b | (u8::from(bit) << (7 - i)))
            })
            .collect()
    }

    /// `value`, or the out-of-band value, in `table`.
    fn huffman(&mut self, table: &Table, value: Option<i64>) {
        let (line, code) = table
            .lines()
            .find(|(l, _)| {
                l.prefix > 0
                    && match (l.kind, value) {
                        (Kind::Oob, None) => true,
                        (Kind::Normal, Some(v)) if l.range < 32 => {
                            l.low <= v && v < l.low + (1 << l.range)
                        }
                        _ => false,
                    }
            })
            .or_else(|| {
                table.lines().find(|(l, _)| match (l.kind, value) {
                    (Kind::Normal, Some(v)) => l.range == 32 && v >= l.low,
                    (Kind::Lower, Some(v)) => v <= l.low,
                    _ => false,
                })
            })
            .unwrap_or_else(|| panic!("no code of {value:?}"));
        self.put(line.prefix, u64::from(code));
        let offset = match (line.kind, value) {
            (Kind::Lower, Some(v)) => line.low - v,
            (_, Some(v)) => v - line.low,
            _ => 0,
        };
        self.put(line.range, offset as u64);
    }
}

#[test]
fn the_standard_tables_have_the_codes_of_b5() {
    // The codes T.88 B.5 prints for some lines of B.8 and B.15.
    let codes = |n: u8| {
        standard(n)
            .lines()
            .map(|(l, c)| (l.low, c))
            .collect::<Vec<_>>()
    };
    let b8 = codes(8);
    assert_eq!(b8[0], (-15, 0xfc));
    assert_eq!(b8[1], (-7, 0x1fc));
    assert_eq!(b8[6], (0, 0x0));
    assert_eq!(b8[20], (0, 0x1));
    assert_eq!(b8[19], (1670, 0x1ff));
    let b15 = codes(15);
    assert_eq!(b15[0], (-24, 0x7c));
    assert_eq!(b15[11], (-25, 0x7e));
    assert_eq!(b15[12], (25, 0x7f));
    let b3 = codes(3);
    assert_eq!(b3[8], (0, 0x3e));
    assert_eq!(b3[6], (-257, 0xff));
}

// The segments.

/// A segment of `kind` with the data, its header in the short form.
fn segment(number: u32, kind: u8, refs: &[u32], data: &[u8]) -> Vec<u8> {
    let mut out = number.to_be_bytes().to_vec();
    out.push(kind);
    assert!(refs.len() <= 4);
    out.push((refs.len() as u8) << 5);
    refs.iter().for_each(|&r| match number {
        0..=256 => out.push(r as u8),
        257..=65536 => out.extend((r as u16).to_be_bytes()),
        _ => out.extend(r.to_be_bytes()),
    });
    out.push(1);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
    out
}

fn page_info(width: u32, height: u32, flags: u8, striping: u16) -> Vec<u8> {
    let mut out = Vec::new();
    [width, height, 0, 0]
        .iter()
        .for_each(|v| out.extend(v.to_be_bytes()));
    out.push(flags);
    out.extend(striping.to_be_bytes());
    segment(0, 48, &[], &out)
}

fn region_info(width: usize, height: usize, x: u32, y: u32, op: u8) -> Vec<u8> {
    let mut out = Vec::new();
    [width as u32, height as u32, x, y]
        .iter()
        .for_each(|v| out.extend(v.to_be_bytes()));
    out.push(op);
    out
}

fn at_bytes(at: &[(i64, i64)]) -> Vec<u8> {
    at.iter().flat_map(|&(x, y)| [x as u8, y as u8]).collect()
}

const DEFAULT_AT: [(i64, i64); 4] = [(3, -1), (-3, -1), (2, -2), (-2, -2)];

/// The AT pixels a generic region of `template` writes.
fn at_of(template: u8, at: &[(i64, i64)]) -> &[(i64, i64)] {
    if template == 0 { &at[..4] } else { &at[..1] }
}

/// A generic region segment of `image` in arithmetic coding.
#[allow(clippy::too_many_arguments)]
fn generic_segment(
    number: u32,
    kind: u8,
    image: &Image,
    x: u32,
    y: u32,
    op: u8,
    template: u8,
    at: &[(i64, i64)],
    tpgdon: bool,
) -> Vec<u8> {
    let mut data = region_info(width(image), image.len(), x, y, op);
    data.push(template << 1 | u8::from(tpgdon) << 3);
    data.extend(at_bytes(at_of(template, at)));
    let mut enc = Enc::new();
    enc.generic(image, template, at, tpgdon, None);
    data.extend(enc.finish());
    segment(number, kind, &[], &data)
}

fn width(image: &Image) -> usize {
    image.first().map_or(0, Vec::len)
}

/// The samples the decoder gives for `image`: 0 for black, each row on a
/// byte, the pad bits 1.
fn samples(image: &Image) -> Vec<u8> {
    image
        .iter()
        .flat_map(|row| {
            row.chunks(8).map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0xffu8, |b, (i, &black)| b & !(u8::from(black) << (7 - i)))
            })
        })
        .collect()
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

/// An image of blobs and lines, so that the contexts vary.
fn image(random: &mut Random, width: usize, height: usize) -> Image {
    let mut out = vec![vec![false; width]; height];
    (0..(width * height / 12).max(1)).for_each(|_| {
        let (x, y) = (random.below(width as u64), random.below(height as u64));
        let (w, h) = (random.below(4) + 1, random.below(3) + 1);
        (y..(y + h).min(height))
            .for_each(|v| (x..(x + w).min(width)).for_each(|u| out[v][u] = true));
    });
    out
}

/// `below` with `above` drawn on it at `(x, y)` with the operator `op`.
fn draw(below: &mut Image, above: &Image, x: i64, y: i64, op: u8) {
    for (v, row) in above.iter().enumerate() {
        for (u, &b) in row.iter().enumerate() {
            let (tx, ty) = (x + u as i64, y + v as i64);
            if tx < 0 || ty < 0 || ty as usize >= below.len() || tx as usize >= width(below) {
                continue;
            }
            let p = &mut below[ty as usize][tx as usize];
            *p = match op {
                0 => *p | b,
                1 => *p & b,
                2 => *p ^ b,
                3 => !(*p ^ b),
                _ => b,
            };
        }
    }
}

fn page(image: &Image, flags: u8) -> Vec<u8> {
    page_info(width(image) as u32, image.len() as u32, flags, 0)
}

#[test]
fn adr0070_i1_one_black_pixel_in_a_generic_region_of_template_0() {
    let image = vec![vec![true]];
    let mut data = page(&image, 0);
    data.extend(generic_segment(
        1,
        38,
        &image,
        0,
        0,
        0,
        0,
        &DEFAULT_AT,
        false,
    ));
    assert_eq!(decode(&data, &[], LIMIT).unwrap(), [0x7f]);
}

#[test]
fn adr0070_i1_generic_regions_of_every_template_round_trip() {
    let mut random = Random(0x7001);
    let ats: [[(i64, i64); 4]; 2] = [DEFAULT_AT, [(-2, -1), (1, -3), (-4, -1), (5, -2)]];
    for template in 0..4 {
        for (k, at) in ats.iter().enumerate() {
            for tpgdon in [false, true] {
                let image = image(&mut random, 37, 23);
                let mut data = page(&image, 0);
                data.extend(generic_segment(
                    1, 38, &image, 0, 0, 0, template, at, tpgdon,
                ));
                assert_eq!(
                    decode(&data, &[], LIMIT).unwrap(),
                    samples(&image),
                    "template {template}, AT {k}, TPGDON {tpgdon}"
                );
            }
        }
    }
}

#[test]
fn adr0070_i1_rows_that_tpgdon_predicts_round_trip() {
    let mut random = Random(0x7002);
    let mut image = image(&mut random, 29, 30);
    // White rows at the top, and runs of repeated rows.
    (0..3).for_each(|y| image[y].fill(false));
    (10..16).for_each(|y| image[y] = image[9].clone());
    (20..30).for_each(|y| image[y] = image[19].clone());
    for template in 0..4 {
        let mut data = page(&image, 0);
        data.extend(generic_segment(
            1,
            39,
            &image,
            0,
            0,
            0,
            template,
            &DEFAULT_AT,
            true,
        ));
        assert_eq!(decode(&data, &[], LIMIT).unwrap(), samples(&image));
    }
}

#[test]
fn adr0070_i1_an_mmr_generic_region_round_trips() {
    let mut random = Random(0x7003);
    for (w, h) in [(1, 1), (61, 17), (128, 9)] {
        let image = image(&mut random, w, h);
        for eofb in [false, true] {
            let mut data = region_info(w, h, 0, 0, 0);
            data.push(1);
            data.extend(g4(&image, false, eofb));
            let mut stream = page(&image, 0);
            stream.extend(segment(1, 38, &[], &data));
            assert_eq!(decode(&stream, &[], LIMIT).unwrap(), samples(&image));
        }
    }
}

#[test]
fn adr0070_i1_regions_are_drawn_with_their_operators() {
    let mut random = Random(0x7004);
    for op in 0..5u8 {
        for default in [false, true] {
            let first = image(&mut random, 20, 10);
            let second = image(&mut random, 9, 7);
            let mut expected = vec![vec![default; 24]; 12];
            draw(&mut expected, &first, 2, 1, 0);
            draw(&mut expected, &second, 13, 6, op);
            // The page lets the regions choose their operators.
            let mut data = page_info(24, 12, 0x40 | u8::from(default) << 2, 0);
            data.extend(generic_segment(
                1,
                38,
                &first,
                2,
                1,
                0,
                0,
                &DEFAULT_AT,
                false,
            ));
            data.extend(generic_segment(
                2,
                38,
                &second,
                13,
                6,
                op,
                1,
                &DEFAULT_AT,
                false,
            ));
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&expected),
                "op {op}"
            );
        }
    }
    // Without the override, the default operator of the page (XOR) is
    // used.
    let first = image(&mut random, 8, 8);
    let mut expected = vec![vec![true; 8]; 8];
    draw(&mut expected, &first, 0, 0, 2);
    let mut data = page_info(8, 8, 0x04 | 2 << 3, 0);
    data.extend(generic_segment(
        1,
        38,
        &first,
        0,
        0,
        4,
        0,
        &DEFAULT_AT,
        false,
    ));
    assert_eq!(decode(&data, &[], LIMIT).unwrap(), samples(&expected));
}

#[test]
fn adr0070_i1_a_striped_page_of_unknown_height_ends_at_its_last_stripe() {
    let mut random = Random(0x7005);
    let first = image(&mut random, 16, 5);
    let second = image(&mut random, 16, 6);
    let mut data = page_info(16, 0xffff_ffff, 0, 0x8000 | 8);
    data.extend(generic_segment(
        1,
        38,
        &first,
        0,
        0,
        0,
        0,
        &DEFAULT_AT,
        false,
    ));
    data.extend(segment(2, 50, &[], &7u32.to_be_bytes()));
    data.extend(generic_segment(
        3,
        38,
        &second,
        0,
        8,
        0,
        0,
        &DEFAULT_AT,
        false,
    ));
    data.extend(segment(4, 50, &[], &15u32.to_be_bytes()));
    data.extend(segment(5, 49, &[], &[]));
    let mut expected = vec![vec![false; 16]; 16];
    draw(&mut expected, &first, 0, 0, 0);
    draw(&mut expected, &second, 0, 8, 0);
    assert_eq!(decode(&data, &[], LIMIT).unwrap(), samples(&expected));
}

// Symbols and text regions.

/// The placement of a symbol in a text region: the symbol, its top left
/// pixel, and for a refinement the bitmap it is refined to with its
/// `RDX`, `RDY` and template.
struct Instance {
    id: usize,
    x: i64,
    y: i64,
    refined: Option<(Image, i64, i64)>,
}

/// The parameters of a text region segment.
#[derive(Clone, Copy)]
struct TextParams {
    huffman: bool,
    refine: bool,
    log_strips: u32,
    corner: u8,
    transposed: bool,
    op: u8,
    default: bool,
    ds_offset: i64,
    template: u8,
    at: [(i64, i64); 2],
}

const TEXT: TextParams = TextParams {
    huffman: false,
    refine: false,
    log_strips: 0,
    corner: 1,
    transposed: false,
    op: 0,
    default: false,
    ds_offset: 0,
    template: 0,
    at: [(-1, -1), (-1, -1)],
};

/// The text region `width × height` of the instances, and the region the
/// decoder should give.
struct TextRegion {
    data: Vec<u8>,
    expected: Image,
}

/// The coder of the integers and IDs of a text region: arithmetic, or
/// Huffman with the standard tables of the flags 0.
enum Coder<'a> {
    Arith(&'a mut Enc, u32),
    Huffman(&'a mut Bits, &'a [u8]),
}

impl Coder<'_> {
    fn int(&mut self, name: &'static str, table: u8, v: Option<i64>) {
        match self {
            Coder::Arith(enc, _) => enc.int(name, v),
            Coder::Huffman(bits, _) => bits.huffman(&standard(table), v),
        }
    }
}

/// The text region coding (T.88 6.4) of the instances, in their order;
/// returns the region the decoder should give.
#[allow(clippy::too_many_arguments)]
fn text_coding(
    coder: &mut Coder,
    symbols: &[Image],
    instances: &[Instance],
    p: &TextParams,
    width: usize,
    height: usize,
    tables: [u8; 4],
) -> Image {
    let [fs_table, ds_table, dt_table, rd_table] = tables;
    let strips = 1i64 << p.log_strips;
    let right = p.corner & 2 != 0;
    let bottom = p.corner & 1 == 0;
    let mut expected = vec![vec![p.default; width]; height];
    // The S and T of the reference corner, and the cursor moves before
    // and after the symbol (T.88 6.4.5).
    let mut placed: Vec<(i64, i64, i64, i64, &Instance, &Image)> = instances
        .iter()
        .map(|i| {
            let bitmap = i.refined.as_ref().map_or(&symbols[i.id], |r| &r.0);
            let (w, h) = (width_of(bitmap) as i64, bitmap.len() as i64);
            let (s, t, pre, post) = if p.transposed {
                (
                    if bottom { i.y + h - 1 } else { i.y },
                    if right { i.x + w - 1 } else { i.x },
                    if bottom { h - 1 } else { 0 },
                    if bottom { 0 } else { h - 1 },
                )
            } else {
                (
                    if right { i.x + w - 1 } else { i.x },
                    if bottom { i.y + h - 1 } else { i.y },
                    if right { w - 1 } else { 0 },
                    if right { 0 } else { w - 1 },
                )
            };
            (s, t, pre, post, i, bitmap)
        })
        .collect();
    // The strips go down, as B.11 has no delta below 1.
    placed.sort_by_key(|p| p.1.div_euclid(strips));
    let mut strip_t = -strips;
    coder.int("IADT", dt_table, Some(1));
    let mut first_s = 0;
    let mut k = 0;
    let mut gr = vec![Cx::default(); 1 << 13];
    while k < placed.len() {
        let strip = placed[k].1.div_euclid(strips) * strips;
        coder.int("IADT", dt_table, Some((strip - strip_t) / strips));
        strip_t = strip;
        let mut cursor = 0;
        let mut first = true;
        while k < placed.len() && placed[k].1.div_euclid(strips) * strips == strip {
            let (s, t, pre, post, instance, bitmap) = placed[k];
            let before = s - pre;
            if first {
                coder.int("IAFS", fs_table, Some(before - first_s));
                first_s = before;
                first = false;
            } else {
                coder.int("IADS", ds_table, Some(before - cursor - p.ds_offset));
            }
            if strips > 1 {
                match coder {
                    Coder::Arith(enc, _) => enc.int("IAIT", Some(t - strip)),
                    Coder::Huffman(bits, _) => bits.put(p.log_strips as u8, (t - strip) as u64),
                }
            }
            match coder {
                Coder::Arith(enc, len) => {
                    let len = *len;
                    enc.id(len, instance.id)
                }
                Coder::Huffman(bits, lengths) => {
                    // Fixed-length codes: the IDs in order.
                    let len = lengths[0];
                    bits.put(len, instance.id as u64)
                }
            }
            if p.refine {
                let ri = instance.refined.is_some();
                match coder {
                    Coder::Arith(enc, _) => enc.int("IARI", Some(i64::from(ri))),
                    Coder::Huffman(bits, _) => bits.put(1, u64::from(ri)),
                }
                if let Some((target, rdx, rdy)) = &instance.refined {
                    let symbol = &symbols[instance.id];
                    let rdw = width_of(target) as i64 - width_of(symbol) as i64;
                    let rdh = target.len() as i64 - symbol.len() as i64;
                    coder.int("IARDW", rd_table, Some(rdw));
                    coder.int("IARDH", rd_table, Some(rdh));
                    coder.int("IARDX", rd_table, Some(*rdx));
                    coder.int("IARDY", rd_table, Some(*rdy));
                    let (dx, dy) = ((rdw >> 1) + rdx, (rdh >> 1) + rdy);
                    match coder {
                        Coder::Arith(enc, _) => {
                            enc.refine(target, symbol, dx, dy, p.template, &p.at, false)
                        }
                        Coder::Huffman(bits, _) => {
                            // A coder of its own, over the contexts of the
                            // region (as jbig2dec).
                            let mut enc = Enc::new();
                            enc.gr = std::mem::take(&mut gr);
                            enc.refine(target, symbol, dx, dy, p.template, &p.at, false);
                            gr = std::mem::take(&mut enc.gr);
                            let data = enc.finish();
                            bits.huffman(&standard(1), Some(data.len() as i64));
                            bits.align();
                            data.iter().for_each(|&b| bits.put(8, u64::from(b)));
                        }
                    }
                }
            }
            draw(&mut expected, bitmap, instance.x, instance.y, p.op);
            cursor = s + post;
            k += 1;
        }
        coder.int("IADS", ds_table, None);
    }
    expected
}

fn width_of(image: &Image) -> usize {
    width(image)
}

fn ceil_log2(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        usize::BITS - (n - 1).leading_zeros()
    }
}

/// A text region segment of the instances on `width × height` pixels.
#[allow(clippy::too_many_arguments)]
fn text_region(
    number: u32,
    kind: u8,
    refs: &[u32],
    symbols: &[Image],
    instances: &[Instance],
    p: &TextParams,
    width: usize,
    height: usize,
) -> TextRegion {
    let mut data = region_info(width, height, 0, 0, 0);
    let flags = u16::from(p.huffman)
        | u16::from(p.refine) << 1
        | (p.log_strips as u16) << 2
        | u16::from(p.corner) << 4
        | u16::from(p.transposed) << 6
        | u16::from(p.op) << 7
        | u16::from(p.default) << 9
        | ((p.ds_offset as u16) & 0x1f) << 10
        | u16::from(p.template) << 15;
    data.extend(flags.to_be_bytes());
    if p.huffman {
        // FS B.6, DS B.8, DT B.11, RDW to RDY B.15, RSIZE B.1.
        data.extend(0x1540u16.to_be_bytes());
    }
    if p.refine && p.template == 0 {
        data.extend(at_bytes(&p.at));
    }
    data.extend((instances.len() as u32).to_be_bytes());
    let expected = if p.huffman {
        let mut bits = Bits::default();
        // The run code lengths: 6 bits for every run code, so that the
        // code of a run code is its value.
        (0..35).for_each(|_| bits.put(4, 6));
        let len = ceil_log2(symbols.len()).max(1) as u8;
        symbols.iter().for_each(|_| bits.put(6, u64::from(len)));
        bits.align();
        let lengths = [len];
        let expected = text_coding(
            &mut Coder::Huffman(&mut bits, &lengths),
            symbols,
            instances,
            p,
            width,
            height,
            [6, 8, 11, 15],
        );
        data.extend(bits.bytes());
        expected
    } else {
        let mut enc = Enc::new();
        let expected = text_coding(
            &mut Coder::Arith(&mut enc, ceil_log2(symbols.len())),
            symbols,
            instances,
            p,
            width,
            height,
            [0; 4],
        );
        data.extend(enc.finish());
        expected
    };
    TextRegion {
        data: segment(number, kind, refs, &data),
        expected,
    }
}

/// A symbol dictionary of the symbols, every one exported, in
/// arithmetic coding with `template`, or in Huffman coding with
/// uncompressed or MMR collective bitmaps.
fn symbol_dictionary(
    number: u32,
    refs: &[u32],
    symbols: &[Image],
    huffman: bool,
    template: u8,
    mmr: bool,
) -> Vec<u8> {
    let at = [(3, -1), (-3, -1), (2, -2), (-2, -2)];
    let flags = u16::from(huffman) | u16::from(template) << 10;
    let mut data = flags.to_be_bytes().to_vec();
    if !huffman {
        data.extend(at_bytes(at_of(template, &at)));
    }
    data.extend((symbols.len() as u32).to_be_bytes());
    data.extend((symbols.len() as u32).to_be_bytes());
    // The height classes, in order of height.
    let mut order: Vec<usize> = (0..symbols.len()).collect();
    order.sort_by_key(|&i| symbols[i].len());
    assert!(
        order.iter().enumerate().all(|(k, &i)| k == i),
        "the symbols go in order of height"
    );
    let classes: Vec<Vec<usize>> = order
        .chunk_by(|&a, &b| symbols[a].len() == symbols[b].len())
        .map(<[usize]>::to_vec)
        .collect();
    if huffman {
        let mut bits = Bits::default();
        let mut height = 0;
        for class in &classes {
            let h = symbols[class[0]].len() as i64;
            bits.huffman(&standard(4), Some(h - height));
            height = h;
            let mut w = 0;
            for &i in class {
                let sw = width_of(&symbols[i]) as i64;
                bits.huffman(&standard(2), Some(sw - w));
                w = sw;
            }
            bits.huffman(&standard(2), None);
            let collective: Image = (0..h as usize)
                .map(|y| class.iter().flat_map(|&i| symbols[i][y].clone()).collect())
                .collect();
            if mmr {
                let data = g4(&collective, false, true);
                bits.huffman(&standard(1), Some(data.len() as i64));
                bits.align();
                data.iter().for_each(|&b| bits.put(8, u64::from(b)));
            } else {
                bits.huffman(&standard(1), Some(0));
                bits.align();
                collective.iter().for_each(|row| {
                    row.iter().for_each(|&b| bits.put(1, u64::from(b)));
                    bits.align();
                });
            }
        }
        bits.huffman(&standard(1), Some(0));
        bits.huffman(&standard(1), Some(symbols.len() as i64));
        data.extend(bits.bytes());
    } else {
        let mut enc = Enc::new();
        let mut height = 0;
        for class in &classes {
            let h = symbols[class[0]].len() as i64;
            enc.int("IADH", Some(h - height));
            height = h;
            let mut w = 0;
            for &i in class {
                let sw = width_of(&symbols[i]) as i64;
                enc.int("IADW", Some(sw - w));
                w = sw;
                enc.generic(&symbols[i], template, &at, false, None);
            }
            enc.int("IADW", None);
        }
        enc.int("IAEX", Some(0));
        enc.int("IAEX", Some(symbols.len() as i64));
        data.extend(enc.finish());
    }
    segment(number, 0, refs, &data)
}

/// Symbols of heights 3 to 7 in order of height.
fn symbols(random: &mut Random, count: usize) -> Vec<Image> {
    let mut out: Vec<Image> = (0..count)
        .map(|_| {
            let (w, h) = (random.below(6) + 2, random.below(5) + 3);
            image(random, w, h)
        })
        .collect();
    // B.2 has no negative width deltas.
    out.sort_by_key(|s| (s.len(), width(s)));
    out
}

/// Instances of the symbols at places in a region of `width × height`,
/// in rows, from left to right.
fn instances(random: &mut Random, symbols: &[Image], width: usize, height: usize) -> Vec<Instance> {
    let mut out = Vec::new();
    let mut y = 1;
    while y + 8 < height {
        let mut x = random.below(3) as i64;
        while (x as usize) + 9 < width {
            let id = random.below(symbols.len() as u64);
            out.push(Instance {
                id,
                x,
                y: y as i64 + random.below(2) as i64,
                refined: None,
            });
            x += width_of(&symbols[id]) as i64 + random.below(3) as i64 - 1;
        }
        y += 9;
    }
    out
}

#[test]
fn adr0070_i1_symbols_and_text_regions_in_huffman_round_trip() {
    let mut random = Random(0x7006);
    let symbols = symbols(&mut random, 9);
    for mmr in [false, true] {
        for corner in 0..4 {
            for transposed in [false, true] {
                let p = TextParams {
                    huffman: true,
                    corner,
                    transposed,
                    log_strips: u32::from(corner),
                    ..TEXT
                };
                let instances = instances(&mut random, &symbols, 60, 40);
                let text = text_region(2, 6, &[1], &symbols, &instances, &p, 60, 40);
                let mut data = page_info(60, 40, 0, 0);
                data.extend(symbol_dictionary(1, &[], &symbols, true, 0, mmr));
                data.extend(text.data);
                assert_eq!(
                    decode(&data, &[], LIMIT).unwrap(),
                    samples(&text.expected),
                    "MMR {mmr}, corner {corner}, transposed {transposed}"
                );
            }
        }
    }
}

#[test]
fn adr0070_i1_symbols_and_text_regions_in_arithmetic_coding_round_trip() {
    let mut random = Random(0x7007);
    for template in 0..4 {
        let symbols = symbols(&mut random, 12);
        for (corner, op, default, ds_offset) in [
            (1, 0, false, 0),
            (0, 2, true, -3),
            (3, 3, false, 5),
            (2, 1, true, 1),
        ] {
            let p = TextParams {
                corner,
                op,
                default,
                ds_offset,
                log_strips: u32::from(template),
                transposed: template == 2,
                ..TEXT
            };
            let instances = instances(&mut random, &symbols, 70, 45);
            // The symbols come from two dictionaries.
            let text = text_region(3, 7, &[1, 2], &symbols, &instances, &p, 70, 45);
            let mut data = page_info(70, 45, 0, 0);
            data.extend(symbol_dictionary(
                1,
                &[],
                &symbols[..5],
                false,
                template,
                false,
            ));
            data.extend(symbol_dictionary(
                2,
                &[],
                &symbols[5..],
                false,
                template,
                false,
            ));
            data.extend(text.data);
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&text.expected),
                "template {template}, corner {corner}"
            );
        }
    }
}

/// `image` with a few pixels changed and a column more or less.
fn variant(random: &mut Random, image: &Image) -> Image {
    let (w, h) = (width(image), image.len());
    let new_width = (w as i64 + random.below(3) as i64 - 1).max(1) as usize;
    let mut out: Image = (0..h)
        .map(|y| (0..new_width).map(|x| x < w && image[y][x]).collect())
        .collect();
    (0..2).for_each(|_| {
        let (x, y) = (random.below(new_width as u64), random.below(h as u64));
        out[y][x] = !out[y][x];
    });
    out
}

#[test]
fn adr0070_i1_refinements_in_text_regions_round_trip() {
    let mut random = Random(0x7008);
    let symbols = symbols(&mut random, 6);
    for huffman in [false, true] {
        for template in 0..2 {
            let p = TextParams {
                huffman,
                refine: true,
                template,
                at: [(-1, -1), (-1, -1)],
                ..TEXT
            };
            let mut instances = instances(&mut random, &symbols, 50, 30);
            instances.iter_mut().enumerate().for_each(|(k, i)| {
                if k % 3 == 1 {
                    let rdx = random.below(3) as i64 - 1;
                    i.refined = Some((variant(&mut random, &symbols[i.id]), rdx, 0));
                }
            });
            let text = text_region(2, 6, &[1], &symbols, &instances, &p, 50, 30);
            let mut data = page_info(50, 30, 0, 0);
            data.extend(symbol_dictionary(1, &[], &symbols, huffman, 0, false));
            data.extend(text.data);
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&text.expected),
                "Huffman {huffman}, template {template}"
            );
        }
    }
}

/// A symbol dictionary in arithmetic coding with refinement and
/// aggregation over the input symbol `base`: the symbol 0 refined from
/// `base`, the symbol 1 refined from the symbol 0, and the symbol 2 the
/// aggregate of the symbols 0 and 1. Returns the segments of the input
/// dictionary (1) and of this one (2), and the symbols it exports.
fn refinement_dictionary(random: &mut Random, template: u8) -> (Vec<u8>, Vec<Image>) {
    let base = image(random, 5, 6);
    let first = variant(random, &base);
    let second = variant(random, &first);
    let mut third = vec![vec![false; 13]; 6];
    draw(&mut third, &first, 0, 0, 0);
    draw(&mut third, &second, 7, 0, 0);
    let at = [(-1, -1), (-1, -1)];
    let flags = 2u16 | u16::from(template) << 12;
    let mut data = flags.to_be_bytes().to_vec();
    data.extend(at_bytes(&DEFAULT_AT));
    if template == 0 {
        data.extend(at_bytes(&at));
    }
    data.extend(3u32.to_be_bytes());
    data.extend(3u32.to_be_bytes());
    let mut enc = Enc::new();
    enc.int("IADH", Some(6));
    let mut w = 0;
    for (target, reference, id) in [(&first, &base, 0), (&second, &first, 1)] {
        let tw = width(target) as i64;
        enc.int("IADW", Some(tw - w));
        w = tw;
        enc.int("IAAI", Some(1));
        enc.id(2, id);
        enc.int("IARDX", Some(0));
        enc.int("IARDY", Some(0));
        enc.refine(target, reference, 0, 0, template, &at, false);
    }
    enc.int("IADW", Some(13 - w));
    enc.int("IAAI", Some(2));
    let p = TextParams {
        refine: true,
        template,
        at,
        ..TEXT
    };
    let known = [base.clone(), first.clone(), second.clone()];
    let instances = [
        Instance {
            id: 1,
            x: 0,
            y: 0,
            refined: None,
        },
        Instance {
            id: 2,
            x: 7,
            y: 0,
            refined: None,
        },
    ];
    text_coding(
        &mut Coder::Arith(&mut enc, 2),
        &known,
        &instances,
        &p,
        13,
        6,
        [0; 4],
    );
    enc.int("IADW", None);
    enc.int("IAEX", Some(1));
    enc.int("IAEX", Some(3));
    data.extend(enc.finish());
    let mut segments = symbol_dictionary(1, &[], &[base], false, 1, false);
    segments.extend(segment(2, 0, &[1], &data));
    (segments, vec![first, second, third])
}

#[test]
fn adr0070_i1_refinement_and_aggregation_in_a_symbol_dictionary_round_trip() {
    let mut random = Random(0x7009);
    for template in 0..2 {
        let (dictionaries, symbols) = refinement_dictionary(&mut random, template);
        let instances: Vec<Instance> = (0..3)
            .map(|id| Instance {
                id,
                x: 2 + 15 * id as i64,
                y: 2,
                refined: None,
            })
            .collect();
        let text = text_region(3, 6, &[2], &symbols, &instances, &TEXT, 50, 10);
        let mut data = page_info(50, 10, 0, 0);
        data.extend(dictionaries);
        data.extend(text.data);
        assert_eq!(
            decode(&data, &[], LIMIT).unwrap(),
            samples(&text.expected),
            "template {template}"
        );
    }
}

#[test]
fn adr0070_i1_a_generic_refinement_region_round_trips() {
    let mut random = Random(0x700a);
    let base = image(&mut random, 30, 20);
    let mut target = base.clone();
    (0..12).for_each(|_| {
        let (x, y) = (random.below(30), random.below(20));
        target[y][x] = !target[y][x];
    });
    for template in 0..2u8 {
        for tpgron in [false, true] {
            let at = [(-1, -1), (-1, -1)];
            let refinement = |refs: &[u32], op: u8| {
                let mut data = region_info(30, 20, 3, 2, op);
                data.push(template | u8::from(tpgron) << 1);
                if template == 0 {
                    data.extend(at_bytes(&at));
                }
                let mut enc = Enc::new();
                enc.refine(&target, &base, 0, 0, template, &at, tpgron);
                data.extend(enc.finish());
                segment(2, 42, refs, &data)
            };
            let mut expected = vec![vec![false; 36]; 24];
            draw(&mut expected, &target, 3, 2, 0);
            // The refinement of an intermediate generic region.
            let mut data = page_info(36, 24, 0, 0);
            data.extend(generic_segment(
                1,
                36,
                &base,
                3,
                2,
                0,
                0,
                &DEFAULT_AT,
                false,
            ));
            data.extend(refinement(&[1], 0));
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&expected),
                "template {template}, TPGRON {tpgron}"
            );
            // The refinement of the page, which it replaces.
            let mut data = page_info(36, 24, 0x40, 0);
            data.extend(generic_segment(
                1,
                38,
                &base,
                3,
                2,
                0,
                0,
                &DEFAULT_AT,
                false,
            ));
            data.extend(refinement(&[], 4));
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&expected),
                "page, template {template}, TPGRON {tpgron}"
            );
        }
    }
}

// Halftones.

/// A pattern dictionary of the patterns of `width × height`, in
/// arithmetic coding with `template` or in MMR.
fn pattern_dictionary(number: u32, patterns: &[Image], template: u8, mmr: bool) -> Vec<u8> {
    let (w, h) = (width(&patterns[0]), patterns[0].len());
    let mut data = vec![u8::from(mmr) | template << 1, w as u8, h as u8];
    data.extend((patterns.len() as u32 - 1).to_be_bytes());
    let collective: Image = (0..h)
        .map(|y| patterns.iter().flat_map(|p| p[y].clone()).collect())
        .collect();
    if mmr {
        data.extend(g4(&collective, false, true));
    } else {
        let at = [(-(w as i64), 0), (-3, -1), (2, -2), (-2, -2)];
        let mut enc = Enc::new();
        enc.generic(&collective, template, &at, false, None);
        data.extend(enc.finish());
    }
    segment(number, 16, &[], &data)
}

/// The grid of a halftone region.
struct Grid {
    width: usize,
    height: usize,
    x: i32,
    y: i32,
    rx: u16,
    ry: u16,
}

#[allow(clippy::too_many_arguments)]
fn halftone_region(
    number: u32,
    refs: &[u32],
    patterns: &[Image],
    grid: &Grid,
    values: &[Vec<usize>],
    region: (usize, usize),
    template: u8,
    mmr: bool,
    skip: bool,
    op: u8,
    default: bool,
) -> (Vec<u8>, Image) {
    let (hbw, hbh) = region;
    let (pw, ph) = (width(&patterns[0]) as i64, patterns[0].len() as i64);
    let place = |mg: usize, ng: usize| {
        let (mg, ng) = (mg as i64, ng as i64);
        (
            (i64::from(grid.x) + mg * i64::from(grid.ry) + ng * i64::from(grid.rx)) >> 8,
            (i64::from(grid.y) + mg * i64::from(grid.rx) - ng * i64::from(grid.ry)) >> 8,
        )
    };
    let skipped: Image = (0..grid.height)
        .map(|mg| {
            (0..grid.width)
                .map(|ng| {
                    let (x, y) = place(mg, ng);
                    skip && (x + pw <= 0 || x >= hbw as i64 || y + ph <= 0 || y >= hbh as i64)
                })
                .collect()
        })
        .collect();
    let bpp = ceil_log2(patterns.len());
    let values: Vec<Vec<usize>> = values
        .iter()
        .enumerate()
        .map(|(mg, row)| {
            row.iter()
                .enumerate()
                .map(|(ng, &v)| if skipped[mg][ng] { 0 } else { v })
                .collect()
        })
        .collect();
    let mut data = region_info(hbw, hbh, 0, 0, 0);
    data.push(
        u8::from(mmr) | template << 1 | u8::from(skip) << 3 | op << 4 | u8::from(default) << 7,
    );
    [grid.width as u32, grid.height as u32]
        .iter()
        .for_each(|v| data.extend(v.to_be_bytes()));
    [grid.x, grid.y]
        .iter()
        .for_each(|v| data.extend(v.to_be_bytes()));
    [grid.rx, grid.ry]
        .iter()
        .for_each(|v| data.extend(v.to_be_bytes()));
    let planes: Vec<Image> = (0..bpp)
        .rev()
        .map(|j| {
            values
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|&v| ((v ^ (v >> 1)) >> j) & 1 == 1)
                        .collect()
                })
                .collect()
        })
        .collect();
    if mmr {
        planes
            .iter()
            .for_each(|plane| data.extend(g4(plane, false, true)));
    } else {
        let at = [
            (if template <= 1 { 3 } else { 2 }, -1),
            (-3, -1),
            (2, -2),
            (-2, -2),
        ];
        let mut enc = Enc::new();
        planes
            .iter()
            .for_each(|plane| enc.generic(plane, template, &at, false, skip.then_some(&skipped)));
        data.extend(enc.finish());
    }
    let mut expected = vec![vec![default; hbw]; hbh];
    (0..grid.height).for_each(|mg| {
        (0..grid.width).for_each(|ng| {
            let (x, y) = place(mg, ng);
            draw(&mut expected, &patterns[values[mg][ng]], x, y, op);
        })
    });
    (segment(number, 22, refs, &data), expected)
}

#[test]
fn adr0070_i1_halftone_regions_round_trip() {
    let mut random = Random(0x700b);
    let patterns: Vec<Image> = (0..6).map(|_| image(&mut random, 4, 3)).collect();
    let grids = [
        // An axis-aligned grid.
        Grid {
            width: 9,
            height: 7,
            x: 0,
            y: 0,
            rx: 4 << 8,
            ry: 0,
        },
        // A rotated grid that leaves the region on its sides.
        Grid {
            width: 12,
            height: 10,
            x: -3 << 8,
            y: 9 << 8,
            rx: 3 << 8 | 0x80,
            ry: 1 << 8 | 0x40,
        },
    ];
    for (k, grid) in grids.iter().enumerate() {
        for (template, mmr, skip, op, default) in [
            (0, false, false, 0, false),
            (1, false, true, 2, true),
            (2, false, true, 4, false),
            (3, false, false, 1, true),
            (0, true, false, 3, false),
        ] {
            let values: Vec<Vec<usize>> = (0..grid.height)
                .map(|_| (0..grid.width).map(|_| random.below(6)).collect())
                .collect();
            let (region, expected) = halftone_region(
                2,
                &[1],
                &patterns,
                grid,
                &values,
                (36, 21),
                template,
                mmr,
                skip,
                op,
                default,
            );
            let mut data = page_info(36, 21, 0, 0);
            data.extend(pattern_dictionary(1, &patterns, template, mmr));
            data.extend(region);
            assert_eq!(
                decode(&data, &[], LIMIT).unwrap(),
                samples(&expected),
                "grid {k}, template {template}, MMR {mmr}, skip {skip}"
            );
        }
    }
}

// Globals, limits and unsupported segments.

#[test]
fn adr0070_i2_the_segments_of_jbig2globals_give_the_same_samples_in_the_stream() {
    let mut random = Random(0x700c);
    let symbols = symbols(&mut random, 7);
    let instances = instances(&mut random, &symbols, 40, 30);
    let text = text_region(2, 6, &[1], &symbols, &instances, &TEXT, 40, 30);
    let globals = symbol_dictionary(1, &[], &symbols, false, 0, false);
    let mut stream = page_info(40, 30, 0, 0);
    stream.extend(&text.data);
    let mut whole = globals.clone();
    whole.extend(&stream);
    let apart = decode(&stream, &globals, LIMIT).unwrap();
    assert_eq!(apart, samples(&text.expected));
    assert_eq!(decode(&whole, &[], LIMIT).unwrap(), apart);
}

#[test]
fn adr0070_i3_more_than_2_20_symbols_are_too_large() {
    let dictionary = |new: u32, exported: u32| {
        let mut data = 0u16.to_be_bytes().to_vec();
        data.extend(at_bytes(&DEFAULT_AT));
        data.extend(exported.to_be_bytes());
        data.extend(new.to_be_bytes());
        data.extend([0xff, 0xac]);
        let mut out = page_info(1, 1, 0, 0);
        out.extend(segment(1, 0, &[], &data));
        out
    };
    for (new, exported) in [(1 << 20 | 1, 0), (0, 1 << 20 | 1)] {
        let error = decode(&dictionary(new, exported), &[], LIMIT).unwrap_err();
        assert_eq!(error.to_string(), "JBIG2 data too large");
    }
}

#[test]
fn adr0070_i3_a_symbol_of_more_than_2_24_pixels_is_too_large() {
    let mut enc = Enc::new();
    enc.int("IADH", Some(1 << 12));
    enc.int("IADW", Some((1 << 12) + 1));
    let mut data = 0u16.to_be_bytes().to_vec();
    data.extend(at_bytes(&DEFAULT_AT));
    data.extend(1u32.to_be_bytes());
    data.extend(1u32.to_be_bytes());
    data.extend(enc.finish());
    let mut stream = page_info(1, 1, 0, 0);
    stream.extend(segment(1, 0, &[], &data));
    let error = decode(&stream, &[], LIMIT).unwrap_err();
    assert_eq!(error.to_string(), "JBIG2 data too large");
}

#[test]
fn adr0070_i3_regions_and_pages_past_the_limits_are_too_large() {
    // A region of 2^30 × 2^30 pixels.
    let mut data = region_info(1 << 30, 1 << 30, 0, 0, 0);
    data.push(0);
    data.extend(at_bytes(&DEFAULT_AT));
    let mut stream = page_info(1, 1, 0, 0);
    stream.extend(segment(1, 38, &[], &data));
    let error = decode(&stream, &[], LIMIT).unwrap_err();
    assert_eq!(error.to_string(), "JBIG2 data too large");
    // A page past the expansion limit.
    let stream = page_info(1 << 16, 1 << 14, 0, 0);
    let error = decode(&stream, &[], LIMIT).unwrap_err();
    assert_eq!(error.to_string(), "JBIG2 data too large");
    // A page past the limit of the caller, the size of the image.
    let stream = page_info(64, 64, 0, 0);
    let error = decode(&stream, &[], 64 * 8 - 1).unwrap_err();
    assert_eq!(error, crate::flate::too_large(64 * 8 - 1));
}

#[test]
fn adr0070_i3_a_chain_of_more_than_2_16_segments_is_too_deep() {
    let dictionary = |number: u32| {
        let mut data = 0u16.to_be_bytes().to_vec();
        data.extend(at_bytes(&DEFAULT_AT));
        data.extend(0u32.to_be_bytes());
        data.extend(0u32.to_be_bytes());
        let refs: &[u32] = if number > 1 { &[number - 1] } else { &[] };
        segment(number, 0, refs, &data)
    };
    let chain = |n: u32| {
        let mut out = page_info(1, 1, 0, 0);
        (1..=n).for_each(|k| out.extend(dictionary(k)));
        out
    };
    assert!(decode(&chain(1 << 16), &[], LIMIT).is_ok());
    let error = decode(&chain((1 << 16) + 1), &[], LIMIT).unwrap_err();
    assert_eq!(error.to_string(), "JBIG2 data too large");
}

#[test]
fn adr0070_i5_a_segment_of_type_54_is_unsupported() {
    let mut data = page_info(1, 1, 0, 0);
    data.extend(segment(1, 54, &[], &[0; 4]));
    let error = decode(&data, &[], LIMIT).unwrap_err();
    assert_eq!(error.to_string(), "unsupported JBIG2 segment 54");
    for kind in [1, 5, 17, 21, 37, 41, 55, 61, 63] {
        let mut data = page_info(1, 1, 0, 0);
        data.extend(segment(1, kind, &[], &[]));
        let error = decode(&data, &[], LIMIT).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("unsupported JBIG2 segment {kind}")
        );
    }
}

#[test]
fn adr0070_i5_profiles_extensions_and_ends_are_skipped() {
    let image = vec![vec![true, false, true]];
    let mut data = page(&image, 0);
    data.extend(segment(1, 52, &[], &[0, 0, 0, 0]));
    data.extend(segment(2, 62, &[], &[0, 0, 0, 1, 0xaa]));
    data.extend(generic_segment(
        3,
        38,
        &image,
        0,
        0,
        0,
        0,
        &DEFAULT_AT,
        false,
    ));
    data.extend(segment(4, 49, &[], &[]));
    data.extend(segment(5, 51, &[], &[]));
    assert_eq!(decode(&data, &[], LIMIT).unwrap(), samples(&image));
}

/// A page of `40 × 30` in two parts: a symbol dictionary for
/// `JBIG2Globals`, and the page information and a text region for the
/// stream, with the samples they decode to (0 for black).
pub(crate) fn globals_and_page() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut random = Random(0x700d);
    let symbols = symbols(&mut random, 7);
    let instances = instances(&mut random, &symbols, 40, 30);
    let text = text_region(2, 6, &[1], &symbols, &instances, &TEXT, 40, 30);
    let mut stream = page_info(40, 30, 0, 0);
    stream.extend(&text.data);
    (
        symbol_dictionary(1, &[], &symbols, false, 0, false),
        stream,
        samples(&text.expected),
    )
}

// The work of a call (docs/adr/0083).

#[test]
fn adr0083_i6_work_limit() {
    assert_eq!(work_limit(0), 1 << 20);
    assert_eq!(work_limit(16_760_832), 1_073_741_824);
    assert_eq!(work_limit(16_760_833), 1 << 30);
    assert_eq!(work_limit(usize::MAX), 1 << 30);
}

/// Decodes `data` and `globals` with the work limit of `limit`, asserts
/// that the work stayed within it, and gives the result.
fn within(data: &[u8], globals: &[u8], limit: usize) -> Result<Vec<u8>> {
    let (result, work) = decode_counting(data, globals, limit);
    assert!(
        work <= work_limit(limit),
        "work {work} past {}",
        work_limit(limit)
    );
    result
}

fn too_large_within(data: &[u8], globals: &[u8], limit: usize) {
    let error = within(data, globals, limit).unwrap_err();
    assert_eq!(error.to_string(), "JBIG2 data too large");
}

#[test]
fn adr0083_i1_the_fuzzed_inputs_stay_within_the_limit() {
    let inputs: [(&str, &[u8]); 3] = [
        (
            "slow-data.bin",
            include_bytes!("../../tests/fixtures/fuzz/jbig2/slow-data.bin"),
        ),
        (
            "slow-globals.bin",
            include_bytes!("../../tests/fixtures/fuzz/jbig2/slow-globals.bin"),
        ),
        (
            "slow-ci.bin",
            include_bytes!("../../tests/fixtures/fuzz/jbig2/slow-ci.bin"),
        ),
    ];
    for (name, input) in inputs {
        // The form of the fuzz target: the length of the globals in two
        // bytes, the globals, and the data.
        let n = usize::from(u16::from_be_bytes([input[0], input[1]]));
        let (globals, data) = input[2..].split_at(n.min(input.len() - 2));
        for limit in [1 << 16, 1] {
            let result = within(data, globals, limit);
            if name == "slow-data.bin" {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    "JBIG2 data too large",
                    "{name}, limit {limit}"
                );
            }
        }
    }
}

#[test]
fn adr0083_i1_i3_zero_width_regions_count_their_rows() {
    // An intermediate generic region of width 0 and TPGDON.
    let mut data = region_info(0, 0xffff_ffff, 0, 0, 0);
    data.push(8);
    data.extend(at_bytes(&DEFAULT_AT));
    too_large_within(&segment(1, 36, &[], &data), &[], 1);
    // An immediate refinement region of width 0 and TPGRON over a page of
    // width 0, with no referred region.
    let mut data = region_info(0, 0xffff_ffff, 0, 0, 0);
    data.push(2);
    data.extend(at_bytes(&[(-1, -1), (-1, -1)]));
    let mut stream = page_info(0, 1, 0, 0);
    stream.extend(segment(1, 42, &[], &data));
    too_large_within(&stream, &[], 1);
}

/// The pattern dictionary 1 of one pattern, and an intermediate halftone
/// region of `256 × 256` over it with a grid of `width × height`.
fn one_pattern_halftone(pattern: &Image, width: u32, height: u32) -> Vec<u8> {
    let mut data = region_info(256, 256, 0, 0, 0);
    data.push(0);
    [width, height, 0, 0]
        .iter()
        .for_each(|v| data.extend(v.to_be_bytes()));
    [1u16 << 8, 0]
        .iter()
        .for_each(|v| data.extend(v.to_be_bytes()));
    let mut stream = pattern_dictionary(1, std::slice::from_ref(pattern), 0, false);
    stream.extend(segment(2, 20, &[1], &data));
    stream
}

#[test]
fn adr0083_i1_i3_halftone_cells_count() {
    // A pattern of 255 × 255 on 128 × 128 cells.
    let pattern = vec![vec![true; 255]; 255];
    too_large_within(&one_pattern_halftone(&pattern, 128, 128), &[], 1);
    // A grid of width 0.
    let pattern = vec![vec![true]];
    too_large_within(&one_pattern_halftone(&pattern, 0, 0xffff_ffff), &[], 1);
}

#[test]
fn adr0083_i4_symbol_references_stop_at_the_limit() {
    // A dictionary of 2^20 symbols of 0 × 1 pixels in Huffman coding, and
    // a text region that refers to it twice.
    let empty: Vec<Image> = vec![vec![Vec::new()]; MAX_SYMBOLS];
    let mut data = region_info(1, 1, 0, 0, 0);
    data.extend(0u16.to_be_bytes());
    data.extend(0u32.to_be_bytes());
    let stream = |refs: &[u32]| {
        let mut out = page_info(1, 1, 0, 0);
        out.extend(symbol_dictionary(1, &[], &empty, true, 0, false));
        out.extend(segment(2, 6, refs, &data));
        out
    };
    assert!(within(&stream(&[1]), &[], LIMIT).is_ok());
    too_large_within(&stream(&[1, 1]), &[], LIMIT);
}

#[test]
fn adr0083_i1_i2_work_at_the_limit() {
    let mut random = Random(0x0083);
    let (w, h) = (13, 5);
    let image = image(&mut random, w, h);
    let mut data = page(&image, 0);
    data.extend(generic_segment(
        1,
        38,
        &image,
        0,
        0,
        0,
        0,
        &DEFAULT_AT,
        false,
    ));
    // A row and a decoding a pixel of the region, and the rows and the
    // columns drawn on the page.
    let work = (h + w * h + h * (1 + w)) as u64;
    let (result, counted) = decode_counting(&data, &[], LIMIT);
    assert_eq!(result.unwrap(), samples(&image));
    assert_eq!(counted, work);
    let (result, counted) = decode_within(&data, &[], LIMIT, work);
    assert_eq!(result.unwrap(), samples(&image));
    assert_eq!(counted, work);
    let (result, counted) = decode_within(&data, &[], LIMIT, work - 1);
    assert_eq!(result.unwrap_err().to_string(), "JBIG2 data too large");
    assert!(counted < work);
}
