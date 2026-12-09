//! CCITT fax (ITU-T T.4 and T.6) for `CCITTFaxDecode` streams
//! (docs/adr/0069).
//!
//! The decoder reads the one-dimensional code of T.4 (MH, `K` = 0), the
//! two-dimensional code of T.4 (MR, `K` > 0) and the code of T.6 (G4 and
//! the MMR of JBIG2, `K` < 0). A row is kept as the list of its changing
//! elements, the columns where the colour changes, the first one from
//! white to black. The rows come out packed, a row's end on a byte, the
//! pad bits white. Everything is integer arithmetic.
//!
//! The output is bounded by the limit of the caller before it is
//! allocated when the number of rows is known, and row by row when it is
//! not (docs/adr/0021). Data that ends early or breaks the code is an
//! error, never a panic.

use crate::error::{Error, Result};
use crate::flate;
use std::sync::OnceLock;

/// The parameters of a `CCITTFaxDecode` stage (ISO 32000-2 table 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    /// Negative for T.6, 0 for T.4 MH, positive for T.4 MR.
    pub k: i64,
    /// The pixels of a row, 1 to 2^16.
    pub columns: usize,
    /// The rows of the image, or 0 for as many as the data has.
    pub rows: usize,
    /// Whether every row begins with an EOL.
    pub end_of_line: bool,
    /// Whether every row begins on a byte.
    pub encoded_byte_align: bool,
    /// Whether the data ends with an EOFB (T.6) or an RTC (T.4).
    pub end_of_block: bool,
    /// Whether 1 is black in the output.
    pub black_is_1: bool,
    /// The damaged rows that become copies of the row before them.
    pub damaged_rows_before_error: usize,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            k: 0,
            columns: 1728,
            rows: 0,
            end_of_line: false,
            encoded_byte_align: false,
            end_of_block: true,
            black_is_1: false,
            damaged_rows_before_error: 0,
        }
    }
}

/// The most pixels of a row.
pub const MAX_COLUMNS: usize = 1 << 16;

/// A code of a run: its run length, its length in bits and its bits.
pub(crate) type RunCode = (u16, u8, u16);

/// The terminating and make-up codes of the white runs (T.4 tables 2
/// and 3).
pub(crate) const WHITE: &[RunCode] = &[
    (0, 8, 0b0011_0101),
    (1, 6, 0b00_0111),
    (2, 4, 0b0111),
    (3, 4, 0b1000),
    (4, 4, 0b1011),
    (5, 4, 0b1100),
    (6, 4, 0b1110),
    (7, 4, 0b1111),
    (8, 5, 0b1_0011),
    (9, 5, 0b1_0100),
    (10, 5, 0b0_0111),
    (11, 5, 0b0_1000),
    (12, 6, 0b00_1000),
    (13, 6, 0b00_0011),
    (14, 6, 0b11_0100),
    (15, 6, 0b11_0101),
    (16, 6, 0b10_1010),
    (17, 6, 0b10_1011),
    (18, 7, 0b010_0111),
    (19, 7, 0b000_1100),
    (20, 7, 0b000_1000),
    (21, 7, 0b001_0111),
    (22, 7, 0b000_0011),
    (23, 7, 0b000_0100),
    (24, 7, 0b010_1000),
    (25, 7, 0b010_1011),
    (26, 7, 0b001_0011),
    (27, 7, 0b010_0100),
    (28, 7, 0b001_1000),
    (29, 8, 0b0000_0010),
    (30, 8, 0b0000_0011),
    (31, 8, 0b0001_1010),
    (32, 8, 0b0001_1011),
    (33, 8, 0b0001_0010),
    (34, 8, 0b0001_0011),
    (35, 8, 0b0001_0100),
    (36, 8, 0b0001_0101),
    (37, 8, 0b0001_0110),
    (38, 8, 0b0001_0111),
    (39, 8, 0b0010_1000),
    (40, 8, 0b0010_1001),
    (41, 8, 0b0010_1010),
    (42, 8, 0b0010_1011),
    (43, 8, 0b0010_1100),
    (44, 8, 0b0010_1101),
    (45, 8, 0b0000_0100),
    (46, 8, 0b0000_0101),
    (47, 8, 0b0000_1010),
    (48, 8, 0b0000_1011),
    (49, 8, 0b0101_0010),
    (50, 8, 0b0101_0011),
    (51, 8, 0b0101_0100),
    (52, 8, 0b0101_0101),
    (53, 8, 0b0010_0100),
    (54, 8, 0b0010_0101),
    (55, 8, 0b0101_1000),
    (56, 8, 0b0101_1001),
    (57, 8, 0b0101_1010),
    (58, 8, 0b0101_1011),
    (59, 8, 0b0100_1010),
    (60, 8, 0b0100_1011),
    (61, 8, 0b0011_0010),
    (62, 8, 0b0011_0011),
    (63, 8, 0b0011_0100),
    (64, 5, 0b1_1011),
    (128, 5, 0b1_0010),
    (192, 6, 0b01_0111),
    (256, 7, 0b011_0111),
    (320, 8, 0b0011_0110),
    (384, 8, 0b0011_0111),
    (448, 8, 0b0110_0100),
    (512, 8, 0b0110_0101),
    (576, 8, 0b0110_1000),
    (640, 8, 0b0110_0111),
    (704, 9, 0b0_1100_1100),
    (768, 9, 0b0_1100_1101),
    (832, 9, 0b0_1101_0010),
    (896, 9, 0b0_1101_0011),
    (960, 9, 0b0_1101_0100),
    (1024, 9, 0b0_1101_0101),
    (1088, 9, 0b0_1101_0110),
    (1152, 9, 0b0_1101_0111),
    (1216, 9, 0b0_1101_1000),
    (1280, 9, 0b0_1101_1001),
    (1344, 9, 0b0_1101_1010),
    (1408, 9, 0b0_1101_1011),
    (1472, 9, 0b0_1001_1000),
    (1536, 9, 0b0_1001_1001),
    (1600, 9, 0b0_1001_1010),
    (1664, 6, 0b01_1000),
    (1728, 9, 0b0_1001_1011),
];

/// The terminating and make-up codes of the black runs (T.4 tables 2
/// and 3).
pub(crate) const BLACK: &[RunCode] = &[
    (0, 10, 0b00_0011_0111),
    (1, 3, 0b010),
    (2, 2, 0b11),
    (3, 2, 0b10),
    (4, 3, 0b011),
    (5, 4, 0b0011),
    (6, 4, 0b0010),
    (7, 5, 0b0_0011),
    (8, 6, 0b00_0101),
    (9, 6, 0b00_0100),
    (10, 7, 0b000_0100),
    (11, 7, 0b000_0101),
    (12, 7, 0b000_0111),
    (13, 8, 0b0000_0100),
    (14, 8, 0b0000_0111),
    (15, 9, 0b0_0001_1000),
    (16, 10, 0b00_0001_0111),
    (17, 10, 0b00_0001_1000),
    (18, 10, 0b00_0000_1000),
    (19, 11, 0b000_0110_0111),
    (20, 11, 0b000_0110_1000),
    (21, 11, 0b000_0110_1100),
    (22, 11, 0b000_0011_0111),
    (23, 11, 0b000_0010_1000),
    (24, 11, 0b000_0001_0111),
    (25, 11, 0b000_0001_1000),
    (26, 12, 0b0000_1100_1010),
    (27, 12, 0b0000_1100_1011),
    (28, 12, 0b0000_1100_1100),
    (29, 12, 0b0000_1100_1101),
    (30, 12, 0b0000_0110_1000),
    (31, 12, 0b0000_0110_1001),
    (32, 12, 0b0000_0110_1010),
    (33, 12, 0b0000_0110_1011),
    (34, 12, 0b0000_1101_0010),
    (35, 12, 0b0000_1101_0011),
    (36, 12, 0b0000_1101_0100),
    (37, 12, 0b0000_1101_0101),
    (38, 12, 0b0000_1101_0110),
    (39, 12, 0b0000_1101_0111),
    (40, 12, 0b0000_0110_1100),
    (41, 12, 0b0000_0110_1101),
    (42, 12, 0b0000_1101_1010),
    (43, 12, 0b0000_1101_1011),
    (44, 12, 0b0000_0101_0100),
    (45, 12, 0b0000_0101_0101),
    (46, 12, 0b0000_0101_0110),
    (47, 12, 0b0000_0101_0111),
    (48, 12, 0b0000_0110_0100),
    (49, 12, 0b0000_0110_0101),
    (50, 12, 0b0000_0101_0010),
    (51, 12, 0b0000_0101_0011),
    (52, 12, 0b0000_0010_0100),
    (53, 12, 0b0000_0011_0111),
    (54, 12, 0b0000_0011_1000),
    (55, 12, 0b0000_0010_0111),
    (56, 12, 0b0000_0010_1000),
    (57, 12, 0b0000_0101_1000),
    (58, 12, 0b0000_0101_1001),
    (59, 12, 0b0000_0010_1011),
    (60, 12, 0b0000_0010_1100),
    (61, 12, 0b0000_0101_1010),
    (62, 12, 0b0000_0110_0110),
    (63, 12, 0b0000_0110_0111),
    (64, 10, 0b00_0000_1111),
    (128, 12, 0b0000_1100_1000),
    (192, 12, 0b0000_1100_1001),
    (256, 12, 0b0000_0101_1011),
    (320, 12, 0b0000_0011_0011),
    (384, 12, 0b0000_0011_0100),
    (448, 12, 0b0000_0011_0101),
    (512, 13, 0b0_0000_0110_1100),
    (576, 13, 0b0_0000_0110_1101),
    (640, 13, 0b0_0000_0100_1010),
    (704, 13, 0b0_0000_0100_1011),
    (768, 13, 0b0_0000_0100_1100),
    (832, 13, 0b0_0000_0100_1101),
    (896, 13, 0b0_0000_0111_0010),
    (960, 13, 0b0_0000_0111_0011),
    (1024, 13, 0b0_0000_0111_0100),
    (1088, 13, 0b0_0000_0111_0101),
    (1152, 13, 0b0_0000_0111_0110),
    (1216, 13, 0b0_0000_0111_0111),
    (1280, 13, 0b0_0000_0101_0010),
    (1344, 13, 0b0_0000_0101_0011),
    (1408, 13, 0b0_0000_0101_0100),
    (1472, 13, 0b0_0000_0101_0101),
    (1536, 13, 0b0_0000_0101_1010),
    (1600, 13, 0b0_0000_0101_1011),
    (1664, 13, 0b0_0000_0110_0100),
    (1728, 13, 0b0_0000_0110_0101),
];

/// The make-up codes of both colours for the runs from 1792 (T.4 table
/// 3, extended).
pub(crate) const EXTENDED: &[RunCode] = &[
    (1792, 11, 0b000_0000_1000),
    (1856, 11, 0b000_0000_1100),
    (1920, 11, 0b000_0000_1101),
    (1984, 12, 0b0000_0001_0010),
    (2048, 12, 0b0000_0001_0011),
    (2112, 12, 0b0000_0001_0100),
    (2176, 12, 0b0000_0001_0101),
    (2240, 12, 0b0000_0001_0110),
    (2304, 12, 0b0000_0001_0111),
    (2368, 12, 0b0000_0001_1100),
    (2432, 12, 0b0000_0001_1101),
    (2496, 12, 0b0000_0001_1110),
    (2560, 12, 0b0000_0001_1111),
];

/// Decodes `data` with `params`. `height` is the `Height` of the image
/// when the stream is one: the output has `Height` rows, of which the
/// first `min(Rows, Height)` (all of them when `Rows` is 0) come from the
/// data, and the rows the data lacks are white. Without a height, it has
/// `Rows` rows, or the rows of the data when `Rows` is 0. Each row has `ceil(Columns / 8)` bytes; the
/// output past `limit` bytes is [`flate::too_large`].
pub fn decode(
    data: &[u8],
    params: &Params,
    height: Option<usize>,
    limit: usize,
) -> Result<Vec<u8>> {
    let target = match (params.rows, height) {
        (0, height) => height,
        (rows, Some(height)) => Some(rows.min(height)),
        (rows, None) => Some(rows),
    };
    run(data, params, target, height.or(target), limit).map(|(out, _)| out)
}

/// The bytes of `data` that [`decode`] reads, the last one whole: up to
/// the end of the block or the last row (docs/adr/0068).
pub fn decoded_length(
    data: &[u8],
    params: &Params,
    height: Option<usize>,
    limit: usize,
) -> Result<usize> {
    let target = match (params.rows, height) {
        (0, height) => height,
        (rows, Some(height)) => Some(rows.min(height)),
        (rows, None) => Some(rows),
    };
    run(data, params, target, height.or(target), limit).map(|(_, length)| length)
}

/// Decodes `rows` rows of `columns` pixels of T.6 data, the MMR of JBIG2
/// (T.88 6.2.6): 1 for black, each row on `ceil(columns / 8)` bytes, the
/// rows after an EOFB white. Returns the rows and the bytes of `data`
/// read, the last one whole.
pub fn decode_mmr(
    data: &[u8],
    columns: usize,
    rows: usize,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    let params = Params {
        k: -1,
        columns,
        rows,
        black_is_1: true,
        ..Params::default()
    };
    run(data, &params, Some(rows), Some(rows), limit)
}

/// What stops a row.
enum Fault {
    Corrupt,
    Uncompressed,
}

type Step<T> = std::result::Result<T, Fault>;

/// What the next row of the data is.
enum Line {
    Row,
    End,
}

/// Decodes `target` rows, or the rows of the data when it is `None`, and
/// fills up to `total` rows with white.
fn run(
    data: &[u8],
    p: &Params,
    target: Option<usize>,
    total: Option<usize>,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    let columns = p.columns;
    if columns == 0 {
        return Err(Error::new("unsupported CCITT Columns 0"));
    }
    let row_bytes = columns.div_ceil(8);
    let capacity = match total {
        Some(rows) => rows
            .checked_mul(row_bytes)
            .filter(|&n| n <= limit)
            .ok_or_else(|| flate::too_large(limit))?,
        None => 0,
    };
    let mut out = Vec::with_capacity(capacity);
    let mut bits = Bits::new(data);
    let mut reference = Vec::new();
    let mut row = Vec::new();
    let mut damaged = 0;
    let tolerant = p.end_of_line && p.k >= 0;
    let mut y = 0;
    while target.is_none_or(|rows| y < rows) {
        let line = next(&mut bits, p, &reference, &mut row);
        let changes = match line {
            Ok(Line::End) => break,
            Ok(Line::Row) => {
                std::mem::swap(&mut reference, &mut row);
                &reference
            }
            Err(Fault::Uncompressed) => {
                return Err(Error::new("unsupported CCITT uncompressed mode"));
            }
            Err(Fault::Corrupt) if tolerant && damaged < p.damaged_rows_before_error => {
                // The copy of the row above, whose changes stay the
                // reference of the next row.
                damaged += 1;
                bits.seek_eol();
                &reference
            }
            Err(Fault::Corrupt) => {
                return Err(Error::new(format!("corrupt CCITT data at row {}", y + 1)));
            }
        };
        if row_bytes > limit - out.len() {
            return Err(flate::too_large(limit));
        }
        paint(&mut out, changes, columns, p.black_is_1);
        y += 1;
    }
    if p.k < 0 {
        bits.eofb();
    }
    if let Some(rows) = total {
        out.resize(rows * row_bytes, if p.black_is_1 { 0 } else { 0xff });
    }
    Ok((out, bits.at.div_ceil(8).min(data.len())))
}

/// Reads the next row into `row`, or the end of the data.
fn next(bits: &mut Bits, p: &Params, reference: &[usize], row: &mut Vec<usize>) -> Step<Line> {
    if p.k < 0 {
        // An EOFB may follow the last row before its fill.
        if !bits.eofb() && p.encoded_byte_align {
            bits.align();
        }
        bits.row = bits.at;
        if bits.exhausted() || bits.eofb() {
            return Ok(Line::End);
        }
        two_d(bits, p.columns, reference, row)?;
        return Ok(Line::Row);
    }
    if p.encoded_byte_align && !p.end_of_line {
        bits.align();
    }
    let eol = bits.eol();
    // RTC: the EOL of the row, and another (after the tag of MR).
    if eol && bits.eol_at(usize::from(p.k > 0)) {
        return Ok(Line::End);
    }
    bits.row = bits.at;
    if bits.exhausted() {
        return Ok(Line::End);
    }
    if p.end_of_line && !eol {
        return Err(Fault::Corrupt);
    }
    let two = p.k > 0 && {
        let tag = bits.peek(1);
        bits.take(1)?;
        tag == 0
    };
    if two {
        two_d(bits, p.columns, reference, row)?;
    } else {
        one_d(bits, p.columns, row)?;
    }
    Ok(Line::Row)
}

/// The bits of the data, the first one the most significant bit of the
/// first byte.
struct Bits<'a> {
    data: &'a [u8],
    /// The bit read next.
    at: usize,
    /// The bit after the last 1 bit of the data.
    end: usize,
    /// The first bit of the row being read, after its EOL.
    row: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        let end = data
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |i| i * 8 + 8 - data[i].trailing_zeros() as usize);
        Bits {
            data,
            at: 0,
            end,
            row: 0,
        }
    }

    /// The next `n` bits (1 to 24), zeros past the data.
    fn peek(&self, n: u32) -> u32 {
        let byte = self.at / 8;
        let word = (0..4).fold(0u32, |w, i| {
            (w << 8) | u32::from(self.data.get(byte + i).copied().unwrap_or(0))
        });
        (word << (self.at % 8)) >> (32 - n)
    }

    fn take(&mut self, n: usize) -> Step<()> {
        if n > self.data.len() * 8 - self.at.min(self.data.len() * 8) {
            return Err(Fault::Corrupt);
        }
        self.at += n;
        Ok(())
    }

    fn bit(&self, i: usize) -> bool {
        (self.data[i / 8] >> (7 - i % 8)) & 1 == 1
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// Whether no 1 bit is left.
    fn exhausted(&self) -> bool {
        self.at >= self.end
    }

    /// The zero bits from `from` before a 1, or `None` if no 1 follows.
    fn zeros(&self, from: usize) -> Option<usize> {
        (from..self.end).position(|i| self.bit(i))
    }

    /// Whether 11 or more zeros and a 1 (an EOL after fill) begin `skip`
    /// bits from here.
    fn eol_at(&self, skip: usize) -> bool {
        self.zeros(self.at + skip).is_some_and(|z| z >= 11)
    }

    /// Takes an EOL after fill, if one is next.
    fn eol(&mut self) -> bool {
        match self.zeros(self.at) {
            Some(z) if z >= 11 => {
                self.at += z + 1;
                true
            }
            _ => false,
        }
    }

    /// Takes an EOFB (two EOLs), if one is next.
    fn eofb(&mut self) -> bool {
        if self.peek(24) == 0x00_1001 {
            self.at += 24;
            return true;
        }
        false
    }

    /// Moves to the next EOL after the start of the row, or to the end.
    fn seek_eol(&mut self) {
        let mut at = self.row;
        self.at = loop {
            match self.zeros(at) {
                Some(z) if z >= 11 => break at,
                Some(z) => at += z + 1,
                None => break self.end,
            }
        };
    }
}

/// The lookup of the run codes by their next 13 bits: the length of the
/// code (0 for none) and its run, white then black.
fn tables() -> &'static [Vec<(u8, u16)>; 2] {
    static TABLES: OnceLock<[Vec<(u8, u16)>; 2]> = OnceLock::new();
    TABLES.get_or_init(|| {
        let table = |codes: &[RunCode]| {
            let mut t = vec![(0u8, 0u16); 1 << 13];
            codes.iter().chain(EXTENDED).for_each(|&(run, len, code)| {
                let shift = 13 - usize::from(len);
                let base = usize::from(code) << shift;
                t[base..base + (1 << shift)].fill((len, run));
            });
            t
        };
        [table(WHITE), table(BLACK)]
    })
}

/// A run of make-up codes and a terminating code.
fn read_run(bits: &mut Bits, black: bool, columns: usize) -> Step<usize> {
    let table = &tables()[usize::from(black)];
    let mut total = 0usize;
    loop {
        let (len, run) = table[bits.peek(13) as usize];
        if len == 0 {
            return Err(if bits.peek(12) == 0b0000_0000_1111 {
                Fault::Uncompressed
            } else {
                Fault::Corrupt
            });
        }
        bits.take(usize::from(len))?;
        total += usize::from(run);
        if run < 64 {
            return Ok(total);
        }
        if total > columns {
            return Err(Fault::Corrupt);
        }
    }
}

/// A row of T.4 1D: runs from white, which fill the row.
fn one_d(bits: &mut Bits, columns: usize, row: &mut Vec<usize>) -> Step<()> {
    row.clear();
    let mut at = 0;
    let mut black = false;
    while at < columns {
        at += read_run(bits, black, columns)?;
        if at > columns {
            return Err(Fault::Corrupt);
        }
        row.push(at);
        black = !black;
    }
    Ok(())
}

/// The modes of the two-dimensional code (T.4 table 4).
enum Mode {
    Pass,
    Horizontal,
    Vertical(isize, usize),
    Extension,
    Invalid,
}

/// The mode whose code begins the next 7 bits.
fn mode(bits: u32) -> Mode {
    match bits {
        64.. => Mode::Vertical(0, 1),
        48..=63 => Mode::Vertical(1, 3),
        32..=47 => Mode::Vertical(-1, 3),
        16..=31 => Mode::Horizontal,
        8..=15 => Mode::Pass,
        6 | 7 => Mode::Vertical(2, 6),
        4 | 5 => Mode::Vertical(-2, 6),
        3 => Mode::Vertical(3, 7),
        2 => Mode::Vertical(-3, 7),
        1 => Mode::Extension,
        _ => Mode::Invalid,
    }
}

/// A row of T.4 2D or T.6 against the changes of the row above (T.4
/// 4.2.1.3).
fn two_d(bits: &mut Bits, columns: usize, reference: &[usize], row: &mut Vec<usize>) -> Step<()> {
    row.clear();
    let at = |j: usize| reference.get(j).copied().unwrap_or(columns);
    let mut a0 = 0;
    let mut start = true;
    let mut black = false;
    // The first change of the reference right of a0.
    let mut i = 0;
    while a0 < columns {
        while !start && i < reference.len() && reference[i] <= a0 {
            i += 1;
        }
        // b1 changes to the colour that is not the colour of a0.
        let j = i + usize::from((i % 2 == 1) != black);
        let (b1, b2) = (at(j), at(j + 1));
        match mode(bits.peek(7)) {
            Mode::Pass => {
                bits.take(4)?;
                a0 = b2;
            }
            Mode::Horizontal => {
                bits.take(3)?;
                let a1 = a0 + read_run(bits, black, columns)?;
                let a2 = a1 + read_run(bits, !black, columns)?;
                if a2 > columns {
                    return Err(Fault::Corrupt);
                }
                row.extend([a1, a2]);
                a0 = a2;
            }
            Mode::Vertical(d, len) => {
                bits.take(len)?;
                let a1 = b1
                    .checked_add_signed(d)
                    .filter(|&a1| a1 >= a0 && a1 <= columns)
                    .ok_or(Fault::Corrupt)?;
                row.push(a1);
                a0 = a1;
                black = !black;
            }
            Mode::Extension if bits.peek(10) == 0b00_0000_1111 => {
                return Err(Fault::Uncompressed);
            }
            Mode::Extension | Mode::Invalid => return Err(Fault::Corrupt),
        }
        start = false;
    }
    Ok(())
}

/// Appends the row of `changes`: black from each even change to the
/// next, pad bits white.
fn paint(out: &mut Vec<u8>, changes: &[usize], columns: usize, black_is_1: bool) {
    let begin = out.len();
    out.resize(begin + columns.div_ceil(8), 0);
    let bytes = &mut out[begin..];
    changes.chunks(2).for_each(|span| {
        let from = span[0].min(columns);
        let to = span.get(1).copied().unwrap_or(columns).min(columns);
        fill(bytes, from, to);
    });
    if !black_is_1 {
        bytes.iter_mut().for_each(|b| *b = !*b);
    }
}

/// Sets the bits `from..to`.
fn fill(bytes: &mut [u8], from: usize, to: usize) {
    if from >= to {
        return;
    }
    let (first, last) = (from / 8, (to - 1) / 8);
    let head = 0xffu8 >> (from % 8);
    let tail = 0xffu8 << (7 - (to - 1) % 8);
    if first == last {
        bytes[first] |= head & tail;
    } else {
        bytes[first] |= head;
        bytes[first + 1..last].fill(0xff);
        bytes[last] |= tail;
    }
}

#[cfg(test)]
pub(crate) mod tests;
