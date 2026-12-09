//! The MQ-coder's decoder (ITU-T T.800 Annex C, ITU-T T.88 Annex E),
//! shared by the JPEG 2000 decoder (docs/adr/0071) and the JBIG2 one
//! (docs/adr/0070).
//!
//! The decoder follows the software conventions of T.800 C.3: the
//! register `C` holds the code bits, `A` the interval, and bytes past the
//! end of the data read as `0xFF`, which the decoder treats as a marker
//! and feeds as 1 bits, as T.800 C.3.4 does at a marker.

/// The probability estimation table (T.800 Table C.2): `Qe`, the next
/// index after an MPS and after an LPS, and whether an LPS switches the
/// sense of the MPS.
pub(crate) const TABLE: [(u32, u8, u8, bool); 47] = [
    (0x5601, 1, 1, true),
    (0x3401, 2, 6, false),
    (0x1801, 3, 9, false),
    (0x0AC1, 4, 12, false),
    (0x0521, 5, 29, false),
    (0x0221, 38, 33, false),
    (0x5601, 7, 6, true),
    (0x5401, 8, 14, false),
    (0x4801, 9, 14, false),
    (0x3801, 10, 14, false),
    (0x3001, 11, 17, false),
    (0x2401, 12, 18, false),
    (0x1C01, 13, 20, false),
    (0x1601, 29, 21, false),
    (0x5601, 15, 14, true),
    (0x5401, 16, 14, false),
    (0x5101, 17, 15, false),
    (0x4801, 18, 16, false),
    (0x3801, 19, 17, false),
    (0x3401, 20, 18, false),
    (0x3001, 21, 19, false),
    (0x2801, 22, 19, false),
    (0x2401, 23, 20, false),
    (0x2201, 24, 21, false),
    (0x1C01, 25, 22, false),
    (0x1801, 26, 23, false),
    (0x1601, 27, 24, false),
    (0x1401, 28, 25, false),
    (0x1201, 29, 26, false),
    (0x1101, 30, 27, false),
    (0x0AC1, 31, 28, false),
    (0x09C1, 32, 29, false),
    (0x08A1, 33, 30, false),
    (0x0521, 34, 31, false),
    (0x0441, 35, 32, false),
    (0x02A1, 36, 33, false),
    (0x0221, 37, 34, false),
    (0x0141, 38, 35, false),
    (0x0111, 39, 36, false),
    (0x0085, 40, 37, false),
    (0x0049, 41, 38, false),
    (0x0025, 42, 39, false),
    (0x0015, 43, 40, false),
    (0x0009, 44, 41, false),
    (0x0005, 45, 42, false),
    (0x0001, 45, 43, false),
    (0x5601, 46, 46, false),
];

/// A context: the index into the table and the sense of the MPS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    index: u8,
    mps: u8,
}

impl Context {
    /// The context at `index` of the table with the MPS 0.
    pub const fn new(index: u8) -> Context {
        Context { index, mps: 0 }
    }
}

/// The decoder over one terminated segment of data.
pub struct Decoder<'a> {
    data: &'a [u8],
    /// The position of the current byte `B`.
    pos: usize,
    a: u32,
    c: u32,
    ct: u32,
}

impl<'a> Decoder<'a> {
    /// INITDEC (T.800 Figure C.20).
    pub fn new(data: &'a [u8]) -> Decoder<'a> {
        let mut d = Decoder {
            data,
            pos: 0,
            a: 0x8000,
            c: 0,
            ct: 0,
        };
        d.c = u32::from(d.byte(0)) << 16;
        d.byte_in();
        d.c <<= 7;
        d.ct -= 7;
        d.a = 0x8000;
        d
    }

    fn byte(&self, at: usize) -> u8 {
        self.data.get(at).copied().unwrap_or(0xFF)
    }

    /// BYTEIN (T.800 Figure C.19).
    fn byte_in(&mut self) {
        if self.byte(self.pos) == 0xFF {
            let next = self.byte(self.pos + 1);
            if next > 0x8F {
                self.c += 0xFF00;
                self.ct = 8;
            } else {
                self.pos += 1;
                self.c += u32::from(next) << 9;
                self.ct = 7;
            }
        } else {
            self.pos += 1;
            self.c += u32::from(self.byte(self.pos)) << 8;
            self.ct = 8;
        }
    }

    /// DECODE (T.800 Figure C.15): one decision in the context `cx`.
    pub fn decode(&mut self, cx: &mut Context) -> u8 {
        let (qe, nmps, nlps, switch) = TABLE[usize::from(cx.index)];
        self.a -= qe;
        let d;
        if (self.c >> 16) >= qe {
            self.c -= qe << 16;
            if self.a & 0x8000 != 0 {
                return cx.mps;
            }
            // MPS_EXCHANGE
            if self.a < qe {
                d = 1 - cx.mps;
                if switch {
                    cx.mps = 1 - cx.mps;
                }
                cx.index = nlps;
            } else {
                d = cx.mps;
                cx.index = nmps;
            }
        } else {
            // LPS_EXCHANGE
            if self.a < qe {
                self.a = qe;
                d = cx.mps;
                cx.index = nmps;
            } else {
                self.a = qe;
                d = 1 - cx.mps;
                if switch {
                    cx.mps = 1 - cx.mps;
                }
                cx.index = nlps;
            }
        }
        // RENORMD
        loop {
            if self.ct == 0 {
                self.byte_in();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.a & 0x8000 != 0 {
                break;
            }
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test sequence of T.88 Annex H.2 (the same coder as T.800):
    /// the encoded bytes decode, in one context, to the 256 bits of the
    /// table.
    #[test]
    fn decodes_the_t88_test_sequence() {
        let encoded: [u8; 30] = [
            0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D,
            0xBB, 0x86, 0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF,
            0xFF, 0xAC,
        ];
        let expected: [u8; 32] = [
            0x00, 0x02, 0x00, 0x51, 0x00, 0x00, 0x00, 0xC0, 0x03, 0x52, 0x87, 0x2A, 0xAA, 0xAA,
            0xAA, 0xAA, 0x82, 0xC0, 0x20, 0x00, 0xFC, 0xD7, 0x9E, 0xF6, 0xBF, 0x7F, 0xED, 0x90,
            0x4F, 0x46, 0xA3, 0xBF,
        ];
        let mut d = Decoder::new(&encoded);
        let mut cx = Context::new(0);
        let bits: Vec<u8> = (0..256).map(|_| d.decode(&mut cx)).collect();
        let bytes: Vec<u8> = bits
            .chunks(8)
            .map(|b| b.iter().fold(0, |acc, &bit| acc << 1 | bit))
            .collect();
        assert_eq!(bytes, expected);
    }
}
