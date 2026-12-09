//! The Huffman tables of JBIG2 (T.88 Annex B): the standard tables B.1 to
//! B.15, the tables of a table segment (B.2), the table of the symbol IDs
//! of a text region (7.4.3.1.7), and the reader of their bits.

use super::corrupt;
use crate::error::Result;

/// The kind of a table line (B.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A value of `low` plus an offset of `range` bits; the upper range
    /// line is one of these with 32 bits.
    Normal,
    /// The lower range line: `low` minus an offset of 32 bits.
    Lower,
    /// The out-of-band value.
    Oob,
}

/// A line of a table: its range, the length of its prefix and the bits of
/// its offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) low: i64,
    pub(crate) prefix: u8,
    pub(crate) range: u8,
    pub(crate) kind: Kind,
}

const fn line(low: i64, prefix: u8, range: u8) -> Line {
    Line {
        low,
        prefix,
        range,
        kind: Kind::Normal,
    }
}

const fn lower(low: i64, prefix: u8) -> Line {
    Line {
        low,
        prefix,
        range: 32,
        kind: Kind::Lower,
    }
}

const fn oob(prefix: u8) -> Line {
    Line {
        low: 0,
        prefix,
        range: 0,
        kind: Kind::Oob,
    }
}

/// A table with the prefix codes of B.3: the codes of a length are
/// consecutive, in the order of the lines.
#[derive(Debug)]
pub(crate) struct Table {
    lines: Vec<Line>,
    /// The code of each line, by its index.
    /// Read only by the encoders of the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    codes: Vec<u32>,
    /// The first code of each length.
    first: [u32; 33],
    /// The lines of each length begin at `start[len]` of `order`.
    start: [usize; 34],
    order: Vec<usize>,
}

impl Table {
    /// Assigns the prefix codes (B.3) to `lines`.
    pub(crate) fn new(lines: Vec<Line>) -> Result<Table> {
        if lines.iter().any(|l| l.prefix > 32 || l.range > 32) {
            return Err(corrupt("Huffman table"));
        }
        let mut count = [0usize; 33];
        lines
            .iter()
            .filter(|l| l.prefix > 0)
            .for_each(|l| count[usize::from(l.prefix)] += 1);
        let mut first = [0u32; 33];
        let mut start = [0usize; 34];
        let mut code: u64 = 0;
        for len in 1..=32 {
            code = (code + count[len - 1] as u64) << 1;
            if count[len] as u64 + code > 1u64 << len {
                return Err(corrupt("Huffman table"));
            }
            first[len] = code as u32;
            start[len + 1] = start[len] + count[len];
        }
        let mut next = start;
        let mut order = vec![0; start[33]];
        let mut codes = vec![0; lines.len()];
        lines.iter().enumerate().for_each(|(i, l)| {
            if l.prefix > 0 {
                let len = usize::from(l.prefix);
                codes[i] = first[len] + (next[len] - start[len]) as u32;
                order[next[len]] = i;
                next[len] += 1;
            }
        });
        Ok(Table {
            lines,
            codes,
            first,
            start,
            order,
        })
    }

    /// The value of the next code, `None` for the out-of-band value.
    pub(crate) fn decode(&self, bits: &mut Bits) -> Result<Option<i64>> {
        let mut code = 0u32;
        for len in 1..=32 {
            code = code << 1 | u32::from(bits.bit()?);
            let count = self.start[len + 1] - self.start[len];
            let index = code.wrapping_sub(self.first[len]) as usize;
            if code >= self.first[len] && index < count {
                let line = self.lines[self.order[self.start[len] + index]];
                let offset = i64::from(bits.read(line.range)?);
                return Ok(match line.kind {
                    Kind::Oob => None,
                    Kind::Lower => Some(line.low - offset),
                    Kind::Normal => Some(line.low + offset),
                });
            }
        }
        Err(corrupt("Huffman code"))
    }

    /// The lines and their codes, for the encoders of the tests.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> impl Iterator<Item = (Line, u32)> + '_ {
        self.lines.iter().copied().zip(self.codes.iter().copied())
    }
}

/// The standard table B.`n` (T.88 B.5).
pub(crate) fn standard(n: u8) -> Table {
    let lines: Vec<Line> = match n {
        1 => vec![
            line(0, 1, 4),
            line(16, 2, 8),
            line(272, 3, 16),
            line(65808, 3, 32),
        ],
        2 => vec![
            line(0, 1, 0),
            line(1, 2, 0),
            line(2, 3, 0),
            line(3, 4, 3),
            line(11, 5, 6),
            line(75, 6, 32),
            oob(6),
        ],
        3 => vec![
            line(-256, 8, 8),
            line(0, 1, 0),
            line(1, 2, 0),
            line(2, 3, 0),
            line(3, 4, 3),
            line(11, 5, 6),
            lower(-257, 8),
            line(75, 7, 32),
            oob(6),
        ],
        4 => vec![
            line(1, 1, 0),
            line(2, 2, 0),
            line(3, 3, 0),
            line(4, 4, 3),
            line(12, 5, 6),
            line(76, 5, 32),
        ],
        5 => vec![
            line(-255, 7, 8),
            line(1, 1, 0),
            line(2, 2, 0),
            line(3, 3, 0),
            line(4, 4, 3),
            line(12, 5, 6),
            lower(-256, 7),
            line(76, 6, 32),
        ],
        6 => vec![
            line(-2048, 5, 10),
            line(-1024, 4, 9),
            line(-512, 4, 8),
            line(-256, 4, 7),
            line(-128, 5, 6),
            line(-64, 5, 5),
            line(-32, 4, 5),
            line(0, 2, 7),
            line(128, 3, 7),
            line(256, 3, 8),
            line(512, 4, 9),
            line(1024, 4, 10),
            lower(-2049, 6),
            line(2048, 6, 32),
        ],
        7 => vec![
            line(-1024, 4, 9),
            line(-512, 3, 8),
            line(-256, 4, 7),
            line(-128, 5, 6),
            line(-64, 5, 5),
            line(-32, 4, 5),
            line(0, 4, 5),
            line(32, 5, 5),
            line(64, 5, 6),
            line(128, 4, 7),
            line(256, 3, 8),
            line(512, 3, 9),
            line(1024, 3, 10),
            lower(-1025, 5),
            line(2048, 5, 32),
        ],
        8 => vec![
            line(-15, 8, 3),
            line(-7, 9, 1),
            line(-5, 8, 1),
            line(-3, 9, 0),
            line(-2, 7, 0),
            line(-1, 4, 0),
            line(0, 2, 1),
            line(2, 5, 0),
            line(3, 6, 0),
            line(4, 3, 4),
            line(20, 6, 1),
            line(22, 4, 4),
            line(38, 4, 5),
            line(70, 5, 6),
            line(134, 5, 7),
            line(262, 6, 7),
            line(390, 7, 8),
            line(646, 6, 10),
            lower(-16, 9),
            line(1670, 9, 32),
            oob(2),
        ],
        9 => vec![
            line(-31, 8, 4),
            line(-15, 9, 2),
            line(-11, 8, 2),
            line(-7, 9, 1),
            line(-5, 7, 1),
            line(-3, 4, 1),
            line(-1, 3, 1),
            line(1, 3, 1),
            line(3, 5, 1),
            line(5, 6, 1),
            line(7, 3, 5),
            line(39, 6, 2),
            line(43, 4, 5),
            line(75, 4, 6),
            line(139, 5, 7),
            line(267, 5, 8),
            line(523, 6, 8),
            line(779, 7, 9),
            line(1291, 6, 11),
            lower(-32, 9),
            line(3339, 9, 32),
            oob(2),
        ],
        10 => vec![
            line(-21, 7, 4),
            line(-5, 8, 0),
            line(-4, 7, 0),
            line(-3, 5, 0),
            line(-2, 2, 2),
            line(2, 5, 0),
            line(3, 6, 0),
            line(4, 7, 0),
            line(5, 8, 0),
            line(6, 2, 6),
            line(70, 5, 5),
            line(102, 6, 5),
            line(134, 6, 6),
            line(198, 6, 7),
            line(326, 6, 8),
            line(582, 6, 9),
            line(1094, 6, 10),
            line(2118, 7, 11),
            lower(-22, 8),
            line(4166, 8, 32),
            oob(2),
        ],
        11 => vec![
            line(1, 1, 0),
            line(2, 2, 1),
            line(4, 4, 0),
            line(5, 4, 1),
            line(7, 5, 1),
            line(9, 5, 2),
            line(13, 6, 2),
            line(17, 7, 2),
            line(21, 7, 3),
            line(29, 7, 4),
            line(45, 7, 5),
            line(77, 7, 6),
            line(141, 7, 32),
        ],
        12 => vec![
            line(1, 1, 0),
            line(2, 2, 0),
            line(3, 3, 1),
            line(5, 5, 0),
            line(6, 5, 1),
            line(8, 6, 1),
            line(10, 7, 0),
            line(11, 7, 1),
            line(13, 7, 2),
            line(17, 7, 3),
            line(25, 7, 4),
            line(41, 8, 5),
            line(73, 8, 32),
        ],
        13 => vec![
            line(1, 1, 0),
            line(2, 3, 0),
            line(3, 4, 0),
            line(4, 5, 0),
            line(5, 4, 1),
            line(7, 3, 3),
            line(15, 6, 1),
            line(17, 6, 2),
            line(21, 6, 3),
            line(29, 6, 4),
            line(45, 6, 5),
            line(77, 7, 6),
            line(141, 7, 32),
        ],
        14 => vec![
            line(-2, 3, 0),
            line(-1, 3, 0),
            line(0, 1, 0),
            line(1, 3, 0),
            line(2, 3, 0),
        ],
        _ => vec![
            line(-24, 7, 4),
            line(-8, 6, 2),
            line(-4, 5, 1),
            line(-2, 4, 0),
            line(-1, 3, 0),
            line(0, 1, 0),
            line(1, 3, 0),
            line(2, 4, 0),
            line(3, 5, 1),
            line(5, 6, 2),
            line(9, 7, 4),
            lower(-25, 7),
            line(25, 7, 32),
        ],
    };
    Table::new(lines).expect("the standard tables are valid")
}

/// The table of a table segment (T.88 7.4.13 and B.2).
pub(crate) fn user(data: &[u8]) -> Result<Table> {
    let (&flags, rest) = data.split_first().ok_or_else(|| corrupt("table segment"))?;
    let int = |at: usize| {
        rest.get(at..at + 4)
            .map(|b| i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])))
            .ok_or_else(|| corrupt("table segment"))
    };
    let (low, high) = (int(0)?, int(4)?);
    if low >= high {
        return Err(corrupt("table segment"));
    }
    let prefix_bits = ((flags >> 1) & 7) + 1;
    let range_bits = ((flags >> 4) & 7) + 1;
    let mut bits = Bits::new(&rest[8..]);
    let mut lines = Vec::new();
    let mut current = low;
    while current < high {
        let prefix = bits.read(prefix_bits)? as u8;
        let range = bits.read(range_bits)? as u8;
        if range > 32 {
            return Err(corrupt("table segment"));
        }
        lines.push(line(current, prefix, range));
        current += 1i64 << range;
    }
    lines.push(lower(low - 1, bits.read(prefix_bits)? as u8));
    lines.push(line(high, bits.read(prefix_bits)? as u8, 32));
    if flags & 1 != 0 {
        lines.push(oob(bits.read(prefix_bits)? as u8));
    }
    Table::new(lines)
}

/// The table of the symbol IDs of a text region of `symbols` symbols
/// (T.88 7.4.3.1.7), read from its run codes; the bits after it begin on
/// a byte.
pub(crate) fn symbol_ids(bits: &mut Bits, symbols: usize) -> Result<Table> {
    let runs = Table::new(
        (0..35)
            .map(|i| Ok(line(i, bits.read(4)? as u8, 0)))
            .collect::<Result<Vec<_>>>()?,
    )?;
    let mut lengths: Vec<u8> = Vec::new();
    while lengths.len() < symbols {
        let code = runs
            .decode(bits)?
            .ok_or_else(|| corrupt("symbol ID table"))?;
        let (value, times) = match code {
            0..=31 => (code as u8, 1),
            32 => (
                *lengths.last().ok_or_else(|| corrupt("symbol ID table"))?,
                3 + bits.read(2)? as usize,
            ),
            33 => (0, 3 + bits.read(3)? as usize),
            _ => (0, 11 + bits.read(7)? as usize),
        };
        if times > symbols - lengths.len() {
            return Err(corrupt("symbol ID table"));
        }
        lengths.extend(std::iter::repeat_n(value, times));
    }
    bits.align();
    Table::new(
        lengths
            .iter()
            .enumerate()
            .map(|(i, &prefix)| line(i as i64, prefix, 0))
            .collect(),
    )
}

/// The bits of the data, the first one the most significant of its byte.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, at: 0 }
    }

    pub(crate) fn bit(&mut self) -> Result<u8> {
        let byte = self
            .data
            .get(self.at / 8)
            .ok_or_else(|| corrupt("end of data"))?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Ok(bit)
    }

    /// `n` bits, at most 32, the first one the most significant.
    pub(crate) fn read(&mut self, n: u8) -> Result<u32> {
        (0..n).try_fold(0u32, |v, _| Ok(v << 1 | u32::from(self.bit()?)))
    }

    /// Skips to the start of the next byte.
    pub(crate) fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }

    /// The `n` bytes from the next byte on.
    pub(crate) fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.align();
        let start = self.at / 8;
        let out = start
            .checked_add(n)
            .and_then(|end| self.data.get(start..end))
            .ok_or_else(|| corrupt("end of data"))?;
        self.at += n * 8;
        Ok(out)
    }
}
