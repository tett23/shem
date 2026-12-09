//! The ToUnicode CMap of a font (ISO 32000-1 9.10.3): the Unicode strings
//! of its character codes, from `beginbfchar` and `beginbfrange`
//! (docs/adr/0077).

use std::collections::BTreeMap;

use crate::pdf::lexer::{Lexer, Token, hex_bytes};

/// The most bytes of a value; a longer one is dropped (docs/adr/0077).
pub(crate) const MAX_VALUE_BYTES: usize = 512;

/// A range of codes of one length, and the value of its first code or
/// the values of its codes.
#[derive(Debug)]
struct Range {
    len: usize,
    low: u32,
    high: u32,
    order: usize,
    value: RangeValue,
}

#[derive(Debug)]
enum RangeValue {
    /// UTF-16 units; each code after the first adds one to the last.
    Base(Vec<u16>),
    /// UTF-16 units of each code, `None` for a value that is dropped.
    Each(Vec<Option<Vec<u16>>>),
}

/// The order of an entry of `beginbfchar` and its value, `None` for a
/// value that is dropped.
type Entry = (usize, Option<Vec<u16>>);

/// The Unicode strings of the codes of a ToUnicode CMap. A later entry
/// overrides an earlier one for the same code.
#[derive(Debug, Default)]
pub(crate) struct ToUnicode {
    chars: BTreeMap<(usize, u32), Entry>,
    ranges: Vec<Range>,
}

/// The code of the bytes of a hexadecimal string of 1 to 4 bytes.
fn code_of(raw: &[u8]) -> Option<(usize, u32)> {
    let bytes: Vec<u8> = hex_bytes(raw).collect();
    (1..=4).contains(&bytes.len()).then(|| {
        (
            bytes.len(),
            bytes.iter().fold(0u32, |v, &b| v << 8 | u32::from(b)),
        )
    })
}

/// The UTF-16 units of a value, `None` if it is too long or of odd
/// length.
fn units_of(raw: &[u8]) -> Option<Vec<u16>> {
    let bytes: Vec<u8> = hex_bytes(raw).take(MAX_VALUE_BYTES + 1).collect();
    if bytes.len() > MAX_VALUE_BYTES || !bytes.len().is_multiple_of(2) || bytes.is_empty() {
        return None;
    }
    Some(
        bytes
            .chunks(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect(),
    )
}

/// The scalars of UTF-16 units, `None` if a surrogate is not paired.
fn scalars(units: &[u16]) -> Option<Vec<u32>> {
    char::decode_utf16(units.iter().copied())
        .map(|c| c.ok().map(u32::from))
        .collect()
}

impl ToUnicode {
    /// Reads the mappings of a ToUnicode CMap. What cannot be read ends
    /// the reading; the mappings before it are kept.
    pub(crate) fn parse(data: &[u8]) -> ToUnicode {
        let mut out = ToUnicode::default();
        let mut lexer = Lexer::new(data, 0);
        let mut order = 0usize;
        let mut next = move || lexer.next_token().ok().flatten().map(|(_, t)| t);
        while let Some(token) = next() {
            match token {
                Token::Keyword(b"beginbfchar") => {
                    while let Some(Token::HexString(src)) = next() {
                        let Some(dst) = next() else {
                            return out;
                        };
                        if let Some(code) = code_of(src) {
                            let value = match dst {
                                Token::HexString(raw) => units_of(raw),
                                _ => None,
                            };
                            out.chars.insert(code, (order, value));
                            order += 1;
                        }
                    }
                }
                Token::Keyword(b"beginbfrange") => {
                    while let Some(Token::HexString(low)) = next() {
                        let (Some(Token::HexString(high)), Some(dst)) = (next(), next()) else {
                            return out;
                        };
                        let value = match dst {
                            Token::HexString(raw) => units_of(raw).map(RangeValue::Base),
                            Token::ArrayOpen => {
                                let mut each = Vec::new();
                                loop {
                                    match next() {
                                        Some(Token::HexString(raw)) => each.push(units_of(raw)),
                                        Some(Token::ArrayClose) => break,
                                        _ => return out,
                                    }
                                }
                                Some(RangeValue::Each(each))
                            }
                            _ => None,
                        };
                        if let (Some((len, low)), Some((high_len, high)), Some(value)) =
                            (code_of(low), code_of(high), value)
                            && len == high_len
                            && low <= high
                        {
                            out.ranges.push(Range {
                                len,
                                low,
                                high,
                                order,
                                value,
                            });
                        }
                        order += 1;
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The Unicode string of a code of `len` bytes, or `None` if the
    /// CMap has none or its value is dropped.
    pub(crate) fn get(&self, len: usize, code: u32) -> Option<Vec<u32>> {
        let char_hit = self.chars.get(&(len, code));
        let range_hit = self
            .ranges
            .iter()
            .rev()
            .find(|r| r.len == len && (r.low..=r.high).contains(&code));
        let units: Option<Vec<u16>> = match (char_hit, range_hit) {
            (Some((char_order, value)), range) if range.is_none_or(|r| r.order < *char_order) => {
                value.clone()
            }
            (_, Some(range)) => {
                let offset = code - range.low;
                match &range.value {
                    RangeValue::Base(base) => {
                        let mut units = base.clone();
                        let last = units.last_mut()?;
                        *last = u16::try_from(u32::from(*last) + offset).ok()?;
                        Some(units)
                    }
                    RangeValue::Each(each) => each.get(usize::try_from(offset).ok()?)?.clone(),
                }
            }
            _ => None,
        };
        scalars(&units?)
    }
}

#[cfg(test)]
mod tests {
    use super::ToUnicode;

    #[test]
    fn chars_and_ranges() {
        let map = ToUnicode::parse(
            b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
              1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
              2 beginbfchar <0001> <0041> <0002> <D83DDE00> endbfchar\n\
              2 beginbfrange <0010> <0012> <0915> <0020> <0021> [<0644 0627> <FE91>] endbfrange\n\
              1 beginbfchar <0011> <0042> endbfchar\n\
              1 beginbfchar <0003> <D800> endbfchar\n\
              1 beginbfchar <41> <0061> endbfchar\n\
              endcmap",
        );
        assert_eq!(map.get(2, 1), Some(vec![0x41]));
        assert_eq!(map.get(2, 2), Some(vec![0x1F600]));
        assert_eq!(map.get(2, 0x10), Some(vec![0x0915]));
        assert_eq!(map.get(2, 0x11), Some(vec![0x42]));
        assert_eq!(map.get(2, 0x12), Some(vec![0x0917]));
        assert_eq!(map.get(2, 0x20), Some(vec![0x0644, 0x0627]));
        assert_eq!(map.get(2, 0x21), Some(vec![0xFE91]));
        assert_eq!(map.get(2, 3), None);
        assert_eq!(map.get(2, 0x41), None);
        assert_eq!(map.get(1, 0x41), Some(vec![0x61]));
        assert_eq!(map.get(2, 0x13), None);
    }

    #[test]
    fn a_later_range_overrides_a_char() {
        let map = ToUnicode::parse(
            b"1 beginbfchar <05> <0041> endbfchar 1 beginbfrange <00> <0F> <0061> endbfrange",
        );
        assert_eq!(map.get(1, 5), Some(vec![0x66]));
    }
}
