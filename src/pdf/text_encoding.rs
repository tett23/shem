//! The single-byte PDF text string encoding (Annex D).

const HIGH: [(u8, char); 31] = [
    (0x80, '\u{2022}'),
    (0x81, '\u{2020}'),
    (0x82, '\u{2021}'),
    (0x83, '\u{2026}'),
    (0x84, '\u{2014}'),
    (0x85, '\u{2013}'),
    (0x86, '\u{0192}'),
    (0x87, '\u{2044}'),
    (0x88, '\u{2039}'),
    (0x89, '\u{203A}'),
    (0x8A, '\u{2212}'),
    (0x8B, '\u{2030}'),
    (0x8C, '\u{201E}'),
    (0x8D, '\u{201C}'),
    (0x8E, '\u{201D}'),
    (0x8F, '\u{2018}'),
    (0x90, '\u{2019}'),
    (0x91, '\u{201A}'),
    (0x92, '\u{2122}'),
    (0x93, '\u{FB01}'),
    (0x94, '\u{FB02}'),
    (0x95, '\u{0141}'),
    (0x96, '\u{0152}'),
    (0x97, '\u{0160}'),
    (0x98, '\u{0178}'),
    (0x99, '\u{017D}'),
    (0x9A, '\u{0131}'),
    (0x9B, '\u{0142}'),
    (0x9C, '\u{0153}'),
    (0x9D, '\u{0161}'),
    (0x9E, '\u{017E}'),
];
const LOW: [char; 8] = [
    '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}',
];

/// The byte of PDFDocEncoding for a character, if it has one (Annex D).
pub(super) fn pdf_doc_byte(c: char) -> Option<u8> {
    match u32::from(c) {
        code @ (0x00..=0x17 | 0x20..=0x7E | 0xA1..=0xAC | 0xAE..=0xFF) => Some(code as u8),
        0x20AC => Some(0xA0),
        _ => LOW
            .iter()
            .position(|&l| l == c)
            .map(|i| 0x18 + i as u8)
            .or_else(|| HIGH.iter().find(|&&(_, h)| h == c).map(|&(b, _)| b)),
    }
}

/// A character of PDFDocEncoding, if defined.
pub(crate) fn pdf_doc_char(byte: u8) -> Option<char> {
    match byte {
        0x00..=0x17 | 0x20..=0x7e | 0xa1..=0xac | 0xae..=0xff => Some(char::from(byte)),
        0x18..=0x1f => Some(LOW[usize::from(byte - 0x18)]),
        0x80..=0x9e => Some(HIGH[usize::from(byte - 0x80)].1),
        0xa0 => Some('€'),
        _ => None,
    }
}
