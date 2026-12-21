//! PNG and PPM files, and the Deflate compression for PNG (docs/adr/0007).
//!
//! The bytes of a PNG depend only on the pixels and the version of shem:
//! the chunks are IHDR, one IDAT and IEND; the filter of each row is the
//! one with the smallest sum of absolute values; the compression is a
//! greedy LZ77 with hash chains and the fixed Huffman code.

use crate::flate::adler32;
use crate::raster::Canvas;

/// The table of the CRC-32 (ISO 3309, polynomial 0xEDB88320).
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

/// The tables of the CRC-32 for 8 bytes at a time: table k gives the
/// register of a byte followed by k zero bytes (slicing-by-8).
const CRC_TABLES: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    t[0] = CRC_TABLE;
    let mut k = 1;
    while k < 8 {
        let mut n = 0;
        while n < 256 {
            let c = t[k - 1][n];
            t[k][n] = (c >> 8) ^ CRC_TABLE[(c & 0xff) as usize];
            n += 1;
        }
        k += 1;
    }
    t
};

/// The CRC-32 register after `data`, from the register `c`: 8 bytes at a
/// time, the same register as byte by byte (docs/adr/0015).
fn crc32_update(c: u32, data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<8>();
    let c = words.iter().fold(c, |c, w| {
        let lo = c ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        let hi = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
        let t = &CRC_TABLES;
        t[7][(lo & 0xff) as usize]
            ^ t[6][((lo >> 8) & 0xff) as usize]
            ^ t[5][((lo >> 16) & 0xff) as usize]
            ^ t[4][(lo >> 24) as usize]
            ^ t[3][(hi & 0xff) as usize]
            ^ t[2][((hi >> 8) & 0xff) as usize]
            ^ t[1][((hi >> 16) & 0xff) as usize]
            ^ t[0][(hi >> 24) as usize]
    });
    rest.iter().fold(c, |c, &b| {
        CRC_TABLE[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8)
    })
}

/// The CRC-32 of PNG and zlib (ISO 3309, polynomial 0xEDB88320).
pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(!0, data)
}

/// Writes bits least significant first.
struct BitWriter<'a> {
    bytes: &'a mut Vec<u8>,
    acc: u64,
    count: u32,
}

impl<'a> BitWriter<'a> {
    fn new(bytes: &'a mut Vec<u8>) -> Self {
        Self {
            bytes,
            acc: 0,
            count: 0,
        }
    }

    /// Puts at most 32 bits. The bits are written 32 at a time: fewer than
    /// 32 wait in `acc`, so at most 63 are there (docs/adr/0015).
    fn put(&mut self, value: u32, bits: u32) {
        self.acc |= u64::from(value) << self.count;
        self.count += bits;
        if self.count >= 32 {
            self.bytes
                .extend_from_slice(&(self.acc as u32).to_le_bytes());
            self.acc >>= 32;
            self.count -= 32;
        }
    }

    fn finish(self) {
        let rest = self.count.div_ceil(8) as usize;
        self.bytes
            .extend_from_slice(&self.acc.to_le_bytes()[..rest]);
    }
}

/// `code` of `len` bits, most significant bit first, as the bits to put
/// least significant first.
const fn reverse(code: u32, len: u32) -> u32 {
    let mut r = 0;
    let mut i = 0;
    while i < len {
        r = r << 1 | ((code >> i) & 1);
        i += 1;
    }
    r
}

/// The fixed literal/length codes (RFC 1951 3.2.6), reversed, and their
/// lengths (docs/adr/0015).
const LITERALS: [(u32, u32); 288] = {
    let mut t = [(0, 0); 288];
    let mut sym = 0;
    while sym < 288 {
        let (code, len) = match sym {
            0..=143 => (0x30 + sym, 8),
            144..=255 => (0x190 + sym - 144, 9),
            256..=279 => (sym - 256, 7),
            _ => (0xc0 + sym - 280, 8),
        };
        t[sym as usize] = (reverse(code, len), len);
        sym += 1;
    }
    t
};

/// The fixed literal/length code of a symbol.
fn literal(w: &mut BitWriter, sym: u32) {
    let (code, len) = LITERALS[sym as usize];
    w.put(code, len);
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// The index of the last base that is at most `v`, for every `v` below `N`.
const fn buckets<const N: usize>(bases: &[u16]) -> [u8; N] {
    let mut t = [0u8; N];
    let mut v = 0;
    while v < N {
        let mut k = 0;
        let mut i = 0;
        while i < bases.len() {
            if bases[i] as usize <= v {
                k = i;
            }
            i += 1;
        }
        t[v] = k as u8;
        v += 1;
    }
    t
}

/// The length code of each length; 258 has its own code (285) although
/// 227 + 31 is also 258.
const LENGTH_CODE: [u8; 259] = {
    let mut t = buckets::<259>(&[
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227,
    ]);
    t[258] = 28;
    t
};

/// The distance code of the distances up to 256, and of the others by
/// their bits above the seventh, as zlib does.
const DIST_CODE_LOW: [u8; 257] = buckets::<257>(&DIST_BASE);
const DIST_CODE_HIGH: [u8; 257] = {
    let mut t = [0u8; 257];
    let mut v = 2;
    while v < 257 {
        // The code of the distances (v << 7) + 1 ..= (v + 1) << 7.
        let d = (v << 7) + 1;
        let mut k = 0;
        let mut i = 0;
        while i < DIST_BASE.len() {
            if DIST_BASE[i] as usize <= d {
                k = i;
            }
            i += 1;
        }
        t[v] = k as u8;
        v += 1;
    }
    t
};

fn distance_code(distance: usize) -> usize {
    if distance <= 256 {
        usize::from(DIST_CODE_LOW[distance])
    } else {
        usize::from(DIST_CODE_HIGH[(distance - 1) >> 7])
    }
}

/// The distance codes, reversed, for the five bits of each.
const DIST_CODES: [u32; 30] = {
    let mut t = [0u32; 30];
    let mut d = 0;
    while d < 30 {
        t[d] = reverse(d as u32, 5);
        d += 1;
    }
    t
};

/// A length and a distance: the length code, its extra bits, the distance
/// code and its extra bits, at most 8 + 5 + 5 + 13 = 31 bits, put at once
/// (docs/adr/0015).
fn length_and_distance(w: &mut BitWriter, length: usize, distance: usize) {
    let l = usize::from(LENGTH_CODE[length]);
    let (code, len) = LITERALS[257 + l];
    let d = distance_code(distance);
    let length_extra = u32::from(LENGTH_EXTRA[l]);
    let dist_extra = u32::from(DIST_EXTRA[d]);
    let mut bits = code;
    let mut count = len;
    bits |= ((length - usize::from(LENGTH_BASE[l])) as u32) << count;
    count += length_extra;
    bits |= DIST_CODES[d] << count;
    count += 5;
    bits |= ((distance - usize::from(DIST_BASE[d])) as u32) << count;
    count += dist_extra;
    w.put(bits, count);
}

const WINDOW: usize = 32768;
const HASH_BITS: u32 = 15;
const MAX_CHAIN: usize = 4;
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;
/// No position: the entries of the chains are positions as u32 (docs/adr/0015).
const NONE: u32 = u32::MAX;

fn hash3(b0: u8, b1: u8, b2: u8) -> usize {
    ((usize::from(b0) << 10) ^ (usize::from(b1) << 5) ^ usize::from(b2)) & ((1 << HASH_BITS) - 1)
}

fn hash(d: &[u8], i: usize) -> usize {
    hash3(d[i], d[i + 1], d[i + 2])
}

/// The length of the match of `data[i..i + max]` at `candidate`: 8 bytes at
/// a time, then the first byte that differs (docs/adr/0011).
fn match_length(data: &[u8], candidate: usize, i: usize, max: usize) -> usize {
    let word = |at: usize| u64::from_le_bytes(data[at..at + 8].try_into().unwrap_or([0; 8]));
    let mut len = 0;
    while len + 8 <= max {
        let diff = word(candidate + len) ^ word(i + len);
        if diff != 0 {
            return len + (diff.trailing_zeros() / 8) as usize;
        }
        len += 8;
    }
    if len == max {
        return max;
    }
    if max >= 8 {
        // The last 8 bytes, over bytes already found equal.
        let at = max - 8;
        let diff = word(candidate + at) ^ word(i + at);
        return if diff == 0 {
            max
        } else {
            at + (diff.trailing_zeros() / 8) as usize
        };
    }
    data[candidate..]
        .iter()
        .zip(&data[i..i + max])
        .take_while(|(a, b)| a == b)
        .count()
}

struct DeflateTables {
    head: Box<[u64; 1 << HASH_BITS]>,
    prev: Box<[u32; WINDOW]>,
}

impl DeflateTables {
    fn new() -> Self {
        Self {
            head: vec![0u64; 1 << HASH_BITS]
                .into_boxed_slice()
                .try_into()
                .expect("the table has its size"),
            prev: vec![NONE; WINDOW]
                .into_boxed_slice()
                .try_into()
                .expect("the window has its size"),
        }
    }
}

/// Reusable scratch buffers and generational hash tables for PNG encoding.
#[derive(Default)]
pub struct PngWorkspace {
    raw: Vec<u8>,
    best_row: Vec<u8>,
    cand_row: Vec<u8>,
    deflate_out: Vec<u8>,
    png_out: Vec<u8>,
    /// Lazy-allocated Deflate tables:
    /// - `head`: `(generation << 32) | pos` for `1 << HASH_BITS` (32 Ki) buckets.
    /// - `prev`: `WINDOW` (32 Ki) chain entries, updated only on insertion.
    tables: Option<DeflateTables>,
    generation: u32,
}

impl PngWorkspace {
    fn advance_generation(&mut self) -> u32 {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            if let Some(tables) = &mut self.tables {
                tables.head.fill(0);
            }
            self.generation = 1;
        }
        self.generation
    }
}

/// Deflate with a function for the length of a match, writing into `ws.deflate_out`.
/// Positions are u32, so the data must be shorter than 4 GiB; a page is at most
/// 2^28 pixels (docs/adr/0007), 3 · 2^28 + 2^28 / 1 bytes with the filter bytes.
fn deflate_into(
    data: &[u8],
    match_len: impl Fn(&[u8], usize, usize, usize) -> usize,
    ws: &mut PngWorkspace,
) {
    assert!(data.len() < NONE as usize, "data too large for Deflate");
    let generation = ws.advance_generation();
    let tables = ws.tables.get_or_insert_with(DeflateTables::new);
    let gen_hi = u64::from(generation) << 32;
    let head = &mut tables.head;
    let prev = &mut tables.prev;

    let mut w = BitWriter::new(&mut ws.deflate_out);
    w.put(1, 1); // BFINAL
    w.put(1, 2); // fixed Huffman
    // The last position that starts three bytes, plus one.
    let last = data.len().saturating_sub(MIN_MATCH - 1);
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0, 0);
        // The hash of `i` is reused when `i` is inserted into the chain.
        let h0 = if i < last { hash(data, i) } else { 0 };
        let head_pos = if i < last {
            let entry = head[h0];
            if (entry >> 32) as u32 == generation {
                entry as u32
            } else {
                NONE
            }
        } else {
            NONE
        };
        let max = MAX_MATCH.min(data.len() - i);
        if i < last {
            let mut candidate = head_pos;
            let mut tries = 0;
            // The byte of i at the end of the best match, which a longer
            // match must have at its end (docs/adr/0015).
            let mut scan_end = 0u8;
            while candidate != NONE && i - candidate as usize <= WINDOW && tries < MAX_CHAIN {
                let c = candidate as usize;
                // A candidate whose byte at the end of the best match differs
                // cannot be longer, so its length is not counted
                // (docs/adr/0015); it still counts as a try.
                let len = if best_len > 0 && data[c + best_len] != scan_end {
                    0
                } else {
                    match_len(data, c, i, max)
                };
                if len > best_len {
                    best_len = len;
                    best_dist = i - c;
                    scan_end = data[(i + len).min(data.len() - 1)];
                    if len == max {
                        break;
                    }
                }
                tries += 1;
                let next = prev[c % WINDOW];
                // An entry older than the window was overwritten; stop there.
                if next == NONE || next >= candidate {
                    break;
                }
                candidate = next;
            }
        }
        if best_len >= MIN_MATCH {
            length_and_distance(&mut w, best_len, best_dist);
            if i < last {
                prev[i % WINDOW] = head_pos;
                head[h0] = gen_hi | (i as u64);
            }
            i += best_len;
        } else {
            literal(&mut w, u32::from(data[i]));
            if i < last {
                prev[i % WINDOW] = head_pos;
                head[h0] = gen_hi | (i as u64);
            }
            i += 1;
        }
    }
    literal(&mut w, 256);
    w.finish();
}

fn zlib_into(
    data: &[u8],
    match_len: impl Fn(&[u8], usize, usize, usize) -> usize,
    ws: &mut PngWorkspace,
) {
    ws.deflate_out.clear();
    ws.deflate_out.reserve(data.len() / 8 + 22);
    ws.deflate_out.extend_from_slice(&[0x78, 0x01]);
    deflate_into(data, match_len, ws);
    ws.deflate_out
        .extend_from_slice(&adler32(data).to_be_bytes());
}

/// A zlib stream with a function for the length of a match, for the tests.
#[cfg(test)]
fn zlib_with(data: &[u8], match_len: impl Fn(&[u8], usize, usize, usize) -> usize) -> Vec<u8> {
    let mut ws = PngWorkspace::default();
    zlib_into(data, match_len, &mut ws);
    ws.deflate_out
}

/// A zlib stream (RFC 1950): the header 78 01, Deflate and the Adler-32.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut ws = PngWorkspace::default();
    zlib_into(data, match_length, &mut ws);
    ws.deflate_out
}

/// The Paeth predictor (PNG 9.4).
pub fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// The bytes of a pixel of 8-bit RGB. The filters take the bytes of a pixel
/// as a constant, so that each size has loops of its own (docs/adr/0137).
const BPP: usize = 3;

/// Gives `$body` the bytes of the row filtered by `$kind` as two
/// iterators: `$first`, of the first pixel, which has no left neighbor, and
/// `$rest`, of the others. The first row has no row above (PNG 9.2). Each
/// type is a loop of its own over slices, which the compiler can vectorize
/// (docs/adr/0015).
macro_rules! with_filtered {
    ($bpp:expr, $kind:expr, $row:expr, $prev:expr, |$first:ident, $rest:ident| $body:expr) => {{
        let (row, prev): (&[u8], Option<&[u8]>) = ($row, $prev);
        let head = $bpp.min(row.len());
        let (row_first, row_rest) = row.split_at(head);
        match ($kind, prev) {
            (0, _) | (2, None) => {
                let $first = row_first.iter().copied();
                let $rest = row_rest.iter().copied();
                $body
            }
            (1, _) | (4.., None) => {
                let $first = row_first.iter().copied();
                let $rest = row_rest.iter().zip(row).map(|(&b, &l)| b.wrapping_sub(l));
                $body
            }
            (2, Some(up)) => {
                let $first = row_first.iter().zip(up).map(|(&b, &u)| b.wrapping_sub(u));
                let $rest = row_rest
                    .iter()
                    .zip(&up[head..])
                    .map(|(&b, &u)| b.wrapping_sub(u));
                $body
            }
            (3, None) => {
                let $first = row_first.iter().copied();
                let $rest = row_rest
                    .iter()
                    .zip(row)
                    .map(|(&b, &l)| b.wrapping_sub(l / 2));
                $body
            }
            (3, Some(up)) => {
                let $first = row_first
                    .iter()
                    .zip(up)
                    .map(|(&b, &u)| b.wrapping_sub(u / 2));
                let $rest = row_rest
                    .iter()
                    .zip(row)
                    .zip(&up[head..])
                    .map(|((&b, &l), &u)| {
                        b.wrapping_sub(((u16::from(l) + u16::from(u)) / 2) as u8)
                    });
                $body
            }
            (_, Some(up)) => {
                let $first = row_first.iter().zip(up).map(|(&b, &u)| b.wrapping_sub(u));
                let $rest = row_rest
                    .iter()
                    .zip(row)
                    .zip(up[head..].iter().zip(up))
                    .map(|((&b, &l), (&u, &ul))| b.wrapping_sub(paeth(l, u, ul)));
                $body
            }
        }
    }};
}

/// The sum of the bytes of the row filtered by `kind`, as signed values.
#[cfg(test)]
fn filter_cost(kind: u8, row: &[u8], prev: Option<&[u8]>) -> u64 {
    // A row of at most 2^24 bytes sums to at most 2^31, so its sum is kept
    // in u32, which the compiler adds up in fewer steps than u64.
    if row.len() <= 1 << 24 {
        let cost = |b: u8| u32::from((b as i8).unsigned_abs());
        with_filtered!(BPP, kind, row, prev, |first, rest| u64::from(
            first.map(cost).sum::<u32>() + rest.map(cost).sum::<u32>()
        ))
    } else {
        let cost = |b: u8| u64::from((b as i8).unsigned_abs());
        with_filtered!(BPP, kind, row, prev, |first, rest| first
            .map(cost)
            .sum::<u64>()
            + rest.map(cost).sum::<u64>())
    }
}

/// Writes the row filtered by `kind` into `out`, of the length of the row.
#[cfg(test)]
fn filter_into(kind: u8, row: &[u8], prev: Option<&[u8]>, out: &mut [u8]) {
    let (out_first, out_rest) = out.split_at_mut(BPP.min(row.len()));
    with_filtered!(BPP, kind, row, prev, |first, rest| {
        out_first.iter_mut().zip(first).for_each(|(o, b)| *o = b);
        out_rest.iter_mut().zip(rest).for_each(|(o, b)| *o = b);
    })
}

/// Applies filter `kind` to `row` (with optional previous row `prev`), writing
/// the filtered bytes into `out` and returning the sum of signed absolute values.
/// A pixel has `N` bytes.
fn filter_row_and_cost<const N: usize>(
    kind: u8,
    row: &[u8],
    prev: Option<&[u8]>,
    out: &mut [u8],
) -> u64 {
    let (out_first, out_rest) = out.split_at_mut(N.min(row.len()));
    let cost = |b: u8| u32::from((b as i8).unsigned_abs());
    if row.len() <= 1 << 24 {
        with_filtered!(N, kind, row, prev, |first, rest| {
            let mut sum = 0u32;
            for (o, b) in out_first.iter_mut().zip(first) {
                *o = b;
                sum += cost(b);
            }
            for (o, b) in out_rest.iter_mut().zip(rest) {
                *o = b;
                sum += cost(b);
            }
            u64::from(sum)
        })
    } else {
        with_filtered!(N, kind, row, prev, |first, rest| {
            let mut sum = 0u64;
            for (o, b) in out_first.iter_mut().zip(first) {
                *o = b;
                sum += u64::from(cost(b));
            }
            for (o, b) in out_rest.iter_mut().zip(rest) {
                *o = b;
                sum += u64::from(cost(b));
            }
            sum
        })
    }
}

/// Selects the best filter for `row` using `best_row` and `cand_row` scratch
/// buffers in a single pass, returning `(best_kind, best_is_raw)`.
/// When `best_is_raw` is true (`best_kind == 0`), the unfiltered `row` itself
/// holds the winning bytes; otherwise `best_row` holds them.
fn choose_filter_into<const N: usize>(
    row: &[u8],
    prev: Option<&[u8]>,
    best_row: &mut Vec<u8>,
    cand_row: &mut Vec<u8>,
) -> u8 {
    let cost = |b: u8| u32::from((b as i8).unsigned_abs());
    let mut best_cost = if row.len() <= 1 << 24 {
        u64::from(row.iter().copied().map(cost).sum::<u32>())
    } else {
        row.iter().copied().map(|b| u64::from(cost(b))).sum()
    };
    let mut best_kind = 0u8;
    if best_cost == 0 {
        return 0;
    }
    if prev == Some(row) {
        best_row.fill(0);
        return 2;
    }
    // When `prev` is `None`, kind 2 equals kind 0,
    // so the lowest kind always wins ties.
    let kinds: &[u8] = if prev.is_some() { &[1, 2, 3] } else { &[1, 3] };
    for &kind in kinds {
        let sum = filter_row_and_cost::<N>(kind, row, prev, cand_row);
        if sum < best_cost {
            best_cost = sum;
            best_kind = kind;
            std::mem::swap(best_row, cand_row);
            if best_cost == 0 {
                break;
            }
        }
    }
    best_kind
}

/// The filter type and the filtered row of 8-bit RGB with the smallest sum of
/// the bytes as signed values; the lowest type wins a tie.
pub fn choose_filter(row: &[u8], prev: Option<&[u8]>) -> (u8, Vec<u8>) {
    let mut best_row = vec![0u8; row.len()];
    let mut cand_row = vec![0u8; row.len()];
    let kind = choose_filter_into::<BPP>(row, prev, &mut best_row, &mut cand_row);
    if kind == 0 {
        (0, row.to_vec())
    } else {
        (kind, best_row)
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    out.extend((!crc32_update(crc32_update(!0, kind), data)).to_be_bytes());
}

fn ensure_len(buf: &mut Vec<u8>, need: usize) {
    if buf.len() < need {
        buf.resize(need, 0);
    } else {
        buf.truncate(need);
    }
}

/// The bits of a sample of a grayscale PNG (docs/adr/0137).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrayDepth {
    Eight,
    Sixteen,
}

/// A PNG of 8-bit RGB without interlacing and without ancillary chunks,
/// reusing buffers and hash tables in `ws`.
pub fn encode_png_with<'w>(canvas: &Canvas, ws: &'w mut PngWorkspace) -> &'w [u8] {
    encode_rows::<BPP>(&canvas.pixels, (canvas.width, canvas.height), [8, 2], ws)
}

/// A grayscale PNG without interlacing and without ancillary chunks, with the
/// filters and the Deflate of [`encode_png_with`] (docs/adr/0137). `samples`
/// are the bytes of the rows, those of 16 bits with the high byte first.
pub fn encode_gray_with<'w>(
    samples: &[u8],
    size: (usize, usize),
    depth: GrayDepth,
    ws: &'w mut PngWorkspace,
) -> &'w [u8] {
    match depth {
        GrayDepth::Eight => encode_rows::<1>(samples, size, [8, 0], ws),
        GrayDepth::Sixteen => encode_rows::<2>(samples, size, [16, 0], ws),
    }
}

/// A PNG of rows with `N` bytes a pixel; `format` is the depth and the color
/// type of its IHDR.
fn encode_rows<'w, const N: usize>(
    pixels: &[u8],
    (width, height): (usize, usize),
    format: [u8; 2],
    ws: &'w mut PngWorkspace,
) -> &'w [u8] {
    let stride = width * N;
    let row_count = if stride == 0 {
        0
    } else {
        pixels.len().div_ceil(stride).min(height)
    };
    let raw_len = (stride + 1) * row_count;
    ensure_len(&mut ws.raw, raw_len);
    ensure_len(&mut ws.best_row, stride);
    ensure_len(&mut ws.cand_row, stride);

    if row_count > 0 {
        let mut prev: Option<&[u8]> = None;
        for (out, row) in ws.raw[..raw_len]
            .chunks_mut(stride + 1)
            .zip(pixels.chunks(stride).take(height))
        {
            let kind = choose_filter_into::<N>(row, prev, &mut ws.best_row, &mut ws.cand_row);
            out[0] = kind;
            if kind == 0 {
                out[1..].copy_from_slice(row);
            } else if prev == Some(row) {
                out[1..].fill(0);
            } else {
                out[1..].copy_from_slice(&ws.best_row);
            }
            prev = Some(row);
        }
    }

    let raw = std::mem::take(&mut ws.raw);
    zlib_into(&raw, match_length, ws);
    ws.raw = raw;

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&(width as u32).to_be_bytes());
    ihdr[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    ihdr[8..13].copy_from_slice(&[format[0], format[1], 0, 0, 0]);

    ws.png_out.clear();
    ws.png_out.reserve(ws.deflate_out.len() + 64);
    ws.png_out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    chunk(&mut ws.png_out, b"IHDR", &ihdr);
    chunk(&mut ws.png_out, b"IDAT", &ws.deflate_out);
    chunk(&mut ws.png_out, b"IEND", &[]);
    &ws.png_out
}

/// A PNG of 8-bit RGB without interlacing and without ancillary chunks.
pub fn encode_png(canvas: &Canvas) -> Vec<u8> {
    let mut ws = PngWorkspace::default();
    encode_png_with(canvas, &mut ws);
    ws.png_out
}

/// A binary PPM (P6) of the pixels.
pub fn encode_ppm(canvas: &Canvas) -> Vec<u8> {
    let mut out = Vec::new();
    write_ppm(canvas, &mut out).expect("writing to a Vec does not fail");
    out
}

/// Writes the bytes of [`encode_ppm`] without making them in memory first
/// (docs/adr/0013).
pub fn write_ppm(canvas: &Canvas, out: &mut impl std::io::Write) -> std::io::Result<()> {
    // The header goes in one write: `write!` on an unbuffered file would
    // make one system call per piece.
    out.write_all(format!("P6\n{} {}\n255\n", canvas.width, canvas.height).as_bytes())?;
    out.write_all(&canvas.pixels)
}

#[cfg(test)]
mod tests;

mod proof;

#[cfg(test)]
mod reference;

#[cfg(test)]
mod reference_tests;
