//! The arithmetic coding of JPEG (T.81 Annex D, the QM-coder, and the
//! models of F.1.4.4 and G.1.3), written again from libjpeg's
//! `jdarith.c` (docs/adr/0068).
//!
//! The decoder keeps the register C with a floating cut between the base
//! of the interval and the bits read ahead, as `jdarith.c` does. A marker
//! in the data, or the end of the data, makes the decoder read zeros from
//! then on (T.81 D.2.6); the position of the marker is kept for the
//! reader of markers.

use super::{Frame, Kind, Scan, Step, ZIGZAG, corrupt, next_marker};
use crate::error::Result;

/// T.81 Table D.2 as `jaricom.c` packs it: `Qe << 16 | Next_Index_MPS
/// << 8 | Switch_MPS << 7 | Next_Index_LPS`, and an entry 113 of the fixed
/// probability 0.5 (ITU-T T.851).
pub(super) const TABLE: [u32; 114] = {
    const fn v(qe: u32, lps: u32, mps: u32, switch: u32) -> u32 {
        qe << 16 | mps << 8 | switch << 7 | lps
    }
    [
        v(0x5a1d, 1, 1, 1),
        v(0x2586, 14, 2, 0),
        v(0x1114, 16, 3, 0),
        v(0x080b, 18, 4, 0),
        v(0x03d8, 20, 5, 0),
        v(0x01da, 23, 6, 0),
        v(0x00e5, 25, 7, 0),
        v(0x006f, 28, 8, 0),
        v(0x0036, 30, 9, 0),
        v(0x001a, 33, 10, 0),
        v(0x000d, 35, 11, 0),
        v(0x0006, 9, 12, 0),
        v(0x0003, 10, 13, 0),
        v(0x0001, 12, 13, 0),
        v(0x5a7f, 15, 15, 1),
        v(0x3f25, 36, 16, 0),
        v(0x2cf2, 38, 17, 0),
        v(0x207c, 39, 18, 0),
        v(0x17b9, 40, 19, 0),
        v(0x1182, 42, 20, 0),
        v(0x0cef, 43, 21, 0),
        v(0x09a1, 45, 22, 0),
        v(0x072f, 46, 23, 0),
        v(0x055c, 48, 24, 0),
        v(0x0406, 49, 25, 0),
        v(0x0303, 51, 26, 0),
        v(0x0240, 52, 27, 0),
        v(0x01b1, 54, 28, 0),
        v(0x0144, 56, 29, 0),
        v(0x00f5, 57, 30, 0),
        v(0x00b7, 59, 31, 0),
        v(0x008a, 60, 32, 0),
        v(0x0068, 62, 33, 0),
        v(0x004e, 63, 34, 0),
        v(0x003b, 32, 35, 0),
        v(0x002c, 33, 9, 0),
        v(0x5ae1, 37, 37, 1),
        v(0x484c, 64, 38, 0),
        v(0x3a0d, 65, 39, 0),
        v(0x2ef1, 67, 40, 0),
        v(0x261f, 68, 41, 0),
        v(0x1f33, 69, 42, 0),
        v(0x19a8, 70, 43, 0),
        v(0x1518, 72, 44, 0),
        v(0x1177, 73, 45, 0),
        v(0x0e74, 74, 46, 0),
        v(0x0bfb, 75, 47, 0),
        v(0x09f8, 77, 48, 0),
        v(0x0861, 78, 49, 0),
        v(0x0706, 79, 50, 0),
        v(0x05cd, 48, 51, 0),
        v(0x04de, 50, 52, 0),
        v(0x040f, 50, 53, 0),
        v(0x0363, 51, 54, 0),
        v(0x02d4, 52, 55, 0),
        v(0x025c, 53, 56, 0),
        v(0x01f8, 54, 57, 0),
        v(0x01a4, 55, 58, 0),
        v(0x0160, 56, 59, 0),
        v(0x0125, 57, 60, 0),
        v(0x00f6, 58, 61, 0),
        v(0x00cb, 59, 62, 0),
        v(0x00ab, 61, 63, 0),
        v(0x008f, 61, 32, 0),
        v(0x5b12, 65, 65, 1),
        v(0x4d04, 80, 66, 0),
        v(0x412c, 81, 67, 0),
        v(0x37d8, 82, 68, 0),
        v(0x2fe8, 83, 69, 0),
        v(0x293c, 84, 70, 0),
        v(0x2379, 86, 71, 0),
        v(0x1edf, 87, 72, 0),
        v(0x1aa9, 87, 73, 0),
        v(0x174e, 72, 74, 0),
        v(0x1424, 72, 75, 0),
        v(0x119c, 74, 76, 0),
        v(0x0f6b, 74, 77, 0),
        v(0x0d51, 75, 78, 0),
        v(0x0bb6, 77, 79, 0),
        v(0x0a40, 77, 48, 0),
        v(0x5832, 80, 81, 1),
        v(0x4d1c, 88, 82, 0),
        v(0x438e, 89, 83, 0),
        v(0x3bdd, 90, 84, 0),
        v(0x34ee, 91, 85, 0),
        v(0x2eae, 92, 86, 0),
        v(0x299a, 93, 87, 0),
        v(0x2516, 86, 71, 0),
        v(0x5570, 88, 89, 1),
        v(0x4ca9, 95, 90, 0),
        v(0x44d9, 96, 91, 0),
        v(0x3e22, 97, 92, 0),
        v(0x3824, 99, 93, 0),
        v(0x32b4, 99, 94, 0),
        v(0x2e17, 93, 86, 0),
        v(0x56a8, 95, 96, 1),
        v(0x4f46, 101, 97, 0),
        v(0x47e5, 102, 98, 0),
        v(0x41cf, 103, 99, 0),
        v(0x3c3d, 104, 100, 0),
        v(0x375e, 99, 93, 0),
        v(0x5231, 105, 102, 0),
        v(0x4c0f, 106, 103, 0),
        v(0x4639, 107, 104, 0),
        v(0x415e, 103, 99, 0),
        v(0x5627, 105, 106, 1),
        v(0x50e7, 108, 107, 0),
        v(0x4b85, 109, 103, 0),
        v(0x5597, 110, 109, 0),
        v(0x504f, 111, 107, 0),
        v(0x5a10, 110, 111, 1),
        v(0x5522, 112, 109, 0),
        v(0x59eb, 112, 111, 1),
        v(0x5a1d, 113, 113, 0),
    ]
};

/// The index of the fixed probability 0.5 in [`TABLE`].
const FIXED: u8 = 113;

/// The conditioning of the arithmetic tables (DAC, T.81 B.2.4.3): the
/// bounds `L` and `U` of each DC table and the `Kx` of each AC table.
#[derive(Clone, Copy)]
pub(super) struct Conditioning {
    pub(super) dc: [(u8, u8); 4],
    pub(super) ac: [u8; 4],
}

impl Default for Conditioning {
    /// The defaults of T.81 F.1.4.4: `L` 0, `U` 1 and `Kx` 5.
    fn default() -> Conditioning {
        Conditioning {
            dc: [(0, 1); 4],
            ac: [5; 4],
        }
    }
}

impl Conditioning {
    /// Reads a DAC segment into the conditioning.
    pub(super) fn read(&mut self, body: &[u8]) -> Result<()> {
        if !body.len().is_multiple_of(2) {
            return Err(corrupt("DAC segment length"));
        }
        body.as_chunks::<2>().0.iter().try_for_each(|&[tc_tb, cs]| {
            let (tc, tb) = (tc_tb >> 4, usize::from(tc_tb & 15));
            match (tc, tb) {
                (0, 0..=3) => {
                    let (l, u) = (cs & 15, cs >> 4);
                    if l > u {
                        return Err(corrupt("DAC with L over U"));
                    }
                    self.dc[tb] = (l, u);
                }
                (1, 0..=3) if (1..=63).contains(&cs) => self.ac[tb] = cs,
                _ => return Err(corrupt("DAC table")),
            }
            Ok(())
        })
    }
}

/// The QM-decoder of a stretch of entropy-coded data.
struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
    c: i64,
    a: i64,
    ct: i32,
    /// The position of the marker the decoder met, which it reads as
    /// zeros from then on.
    marker: Option<usize>,
}

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8], pos: usize) -> Decoder<'a> {
        Decoder {
            data,
            pos,
            c: 0,
            a: 0,
            ct: -16,
            marker: None,
        }
    }

    /// The next byte of data, with the stuffed zero after 0xFF removed, or
    /// 0 at a marker or past the data.
    fn byte(&mut self) -> i64 {
        if self.marker.is_some() {
            return 0;
        }
        let Some(&b) = self.data.get(self.pos) else {
            self.marker = Some(self.data.len());
            return 0;
        };
        self.pos += 1;
        if b != 0xFF {
            return i64::from(b);
        }
        while self.data.get(self.pos) == Some(&0xFF) {
            self.pos += 1;
        }
        match self.data.get(self.pos) {
            Some(0) => {
                self.pos += 1;
                0xFF
            }
            Some(_) => {
                self.marker = Some(self.pos - 1);
                0
            }
            None => {
                self.marker = Some(self.data.len());
                0
            }
        }
    }

    /// Decodes a decision with the statistics bin `st` (T.81 D.2.4 to
    /// D.2.6, as `arith_decode` of `jdarith.c`).
    fn decode(&mut self, st: &mut u8) -> u32 {
        while self.a < 0x8000 {
            self.ct -= 1;
            if self.ct < 0 {
                let data = self.byte();
                self.c = (self.c << 8) | data;
                self.ct += 8;
                if self.ct < 0 {
                    self.ct += 1;
                    if self.ct == 0 {
                        self.a = 0x8000;
                    }
                }
            }
            self.a <<= 1;
        }
        let sv = u32::from(*st);
        let entry = TABLE[(sv & 0x7F) as usize];
        let nl = (entry & 0xFF) as u8;
        let nm = ((entry >> 8) & 0xFF) as u8;
        let qe = i64::from(entry >> 16);
        let mps = (sv & 0x80) as u8;
        self.a -= qe;
        let temp = self.a << self.ct;
        if self.c >= temp {
            self.c -= temp;
            if self.a < qe {
                self.a = qe;
                *st = mps ^ nm;
                sv >> 7
            } else {
                self.a = qe;
                *st = mps ^ nl;
                (sv ^ 0x80) >> 7
            }
        } else if self.a < 0x8000 {
            if self.a < qe {
                *st = mps ^ nl;
                (sv ^ 0x80) >> 7
            } else {
                *st = mps ^ nm;
                sv >> 7
            }
        } else {
            sv >> 7
        }
    }

    /// The marker after the data the decoder read: the one it met, or the
    /// next one in the data, and the position after it.
    fn next_marker(&self) -> Result<(u8, usize)> {
        next_marker(self.data, self.marker.unwrap_or(self.pos))
    }
}

/// The statistics of a scan (T.81 F.1.4.4): 64 bins for each DC table
/// and 256 for each AC table, as `jdarith.c` has them.
struct Statistics {
    dc: [[u8; 64]; 4],
    ac: [[u8; 256]; 4],
    fixed: u8,
}

impl Statistics {
    fn new() -> Statistics {
        Statistics {
            dc: [[0; 64]; 4],
            ac: [[0; 256]; 4],
            fixed: FIXED,
        }
    }
}

/// The state of a component of the scan: the DC prediction and the
/// context of its conditioning.
#[derive(Clone, Copy, Default)]
struct Prediction {
    last_dc: i32,
    context: usize,
}

fn magnitude_overflow() -> crate::error::Error {
    corrupt("magnitude of an arithmetic-coded value over 2^15")
}

fn spectral_overflow() -> crate::error::Error {
    corrupt("arithmetic-coded coefficient past the band")
}

/// The magnitude category of a DC difference from the bin `st` (T.81
/// Figure F.23), its further decisions in the bins from X1 = 20: the
/// category's bit and the bin of the magnitude bits less 14.
fn dc_magnitude(dec: &mut Decoder, bins: &mut [u8; 64], st: usize) -> Result<(i32, usize)> {
    let mut st = st;
    let mut m = dec.decode(&mut bins[st]) as i32;
    if m != 0 {
        st = 20;
        while dec.decode(&mut bins[st]) == 1 {
            m <<= 1;
            if m == 0x8000 {
                return Err(magnitude_overflow());
            }
            st += 1;
        }
    }
    Ok((m, st))
}

/// The magnitude category of an AC coefficient from the bin `st` (Figure
/// F.23), its further decisions in the bins from 189 or 217 by `Kx`.
fn ac_magnitude(
    dec: &mut Decoder,
    bins: &mut [u8; 256],
    st: usize,
    k: usize,
    kx: u8,
) -> Result<(i32, usize)> {
    let mut st = st;
    let mut m = dec.decode(&mut bins[st]) as i32;
    if m != 0 && dec.decode(&mut bins[st]) == 1 {
        m <<= 1;
        st = if k <= usize::from(kx) { 189 } else { 217 };
        while dec.decode(&mut bins[st]) == 1 {
            m <<= 1;
            if m == 0x8000 {
                return Err(magnitude_overflow());
            }
            st += 1;
        }
    }
    Ok((m, st))
}

/// The bits of a magnitude `m` (Figure F.24): the value before its sign.
fn magnitude_bits(dec: &mut Decoder, bin: &mut u8, m: i32) -> i32 {
    let (mut v, mut bit) = (m, m >> 1);
    while bit != 0 {
        if dec.decode(bin) == 1 {
            v |= bit;
        }
        bit >>= 1;
    }
    v + 1
}

/// Decodes a DC difference (Figures F.19 to F.24) with the DC bins of
/// `table` and updates the prediction.
fn dc_difference(
    dec: &mut Decoder,
    bins: &mut [u8; 64],
    prediction: &mut Prediction,
    (l, u): (u8, u8),
    differential: bool,
) -> Result<()> {
    let st = prediction.context;
    if dec.decode(&mut bins[st]) == 0 {
        prediction.context = 0;
        if differential {
            prediction.last_dc = 0;
        }
        return Ok(());
    }
    let sign = dec.decode(&mut bins[st + 1]) as usize;
    let st = st + 2 + sign;
    let (m, st) = dc_magnitude(dec, bins, st)?;
    prediction.context = if m < (1 << l) >> 1 {
        0
    } else if m > (1 << u) >> 1 {
        12 + sign * 4
    } else {
        4 + sign * 4
    };
    let v = magnitude_bits(dec, &mut bins[st + 14], m);
    let v = if sign == 1 { -v } else { v };
    prediction.last_dc = if differential {
        v & 0xFFFF
    } else {
        (prediction.last_dc + v) & 0xFFFF
    };
    Ok(())
}

/// Decodes the AC coefficients `ss..=se` of a block (Figure F.20) into
/// `block`, shifted by `al`.
fn ac_coefficients(
    dec: &mut Decoder,
    bins: &mut [u8; 256],
    fixed: &mut u8,
    kx: u8,
    block: &mut [i16],
    (ss, se, al): (usize, usize, u32),
) -> Result<()> {
    let mut k = ss;
    while k <= se {
        let mut st = 3 * (k - 1);
        if dec.decode(&mut bins[st]) == 1 {
            break;
        }
        while dec.decode(&mut bins[st + 1]) == 0 {
            st += 3;
            k += 1;
            if k > se {
                return Err(spectral_overflow());
            }
        }
        let sign = dec.decode(fixed);
        let st = st + 2;
        let (m, st) = ac_magnitude(dec, bins, st, k, kx)?;
        let v = magnitude_bits(dec, &mut bins[st + 14], m);
        let v = if sign == 1 { -v } else { v };
        block[ZIGZAG[k]] = ((v as u32) << al) as i16;
        k += 1;
    }
    Ok(())
}

/// Refines the AC coefficients `ss..=se` of a block by a bit (Figure
/// G.10 for arithmetic coding, as `decode_mcu_AC_refine`).
fn ac_refine(
    dec: &mut Decoder,
    bins: &mut [u8; 256],
    fixed: &mut u8,
    block: &mut [i16],
    (ss, se, al): (usize, usize, u32),
) -> Result<()> {
    let p1 = 1i32 << al;
    let m1 = -1i32 << al;
    let kex = (1..=se).rev().find(|&k| block[ZIGZAG[k]] != 0).unwrap_or(0);
    let mut k = ss;
    while k <= se {
        let mut st = 3 * (k - 1);
        if k > kex && dec.decode(&mut bins[st]) == 1 {
            break;
        }
        loop {
            let coef = &mut block[ZIGZAG[k]];
            if *coef != 0 {
                if dec.decode(&mut bins[st + 2]) == 1 {
                    let step = if *coef < 0 { m1 } else { p1 };
                    *coef = (i32::from(*coef) + step) as i16;
                }
                break;
            }
            if dec.decode(&mut bins[st + 1]) == 1 {
                *coef = if dec.decode(fixed) == 1 { m1 } else { p1 } as i16;
                break;
            }
            st += 3;
            k += 1;
            if k > se {
                return Err(spectral_overflow());
            }
        }
        k += 1;
    }
    Ok(())
}

/// Decodes the arithmetic-coded data of a scan that starts at `pos`, and
/// returns the position of the marker after it.
pub(super) fn decode_scan(
    data: &[u8],
    pos: usize,
    frame: &mut Frame,
    conditioning: &Conditioning,
    scan: &Scan,
    restart_interval: usize,
) -> Result<usize> {
    let mut stats = Statistics::new();
    let mut predictions = vec![Prediction::default(); scan.components.len()];
    let mut dec = Decoder::new(data, pos);
    let band = (scan.ss, scan.se, scan.al);
    let differential = frame.differential;
    super::for_each_block(frame, scan, restart_interval, |frame, step| {
        let (n, row, col) = match step {
            Step::Restart(expected) => {
                let (marker, after) = dec.next_marker()?;
                if marker != expected {
                    return Err(super::unexpected_marker(marker, expected));
                }
                dec = Decoder::new(data, after);
                stats = Statistics::new();
                predictions.fill(Prediction::default());
                return Ok(());
            }
            Step::Block { n, row, col } => (n, row, col),
        };
        let (index, td, ta) = scan.components[n];
        let (td, ta) = (td.unwrap_or(0), ta.unwrap_or(0));
        let component = &mut frame.components[index];
        let at = (row * component.stride + col) * 64;
        let block = &mut component.coefs[at..at + 64];
        let dc = conditioning.dc[td];
        match scan.kind {
            Kind::Sequential => {
                dc_difference(
                    &mut dec,
                    &mut stats.dc[td],
                    &mut predictions[n],
                    dc,
                    differential,
                )?;
                block[0] = predictions[n].last_dc as u16 as i16;
                let kx = conditioning.ac[ta];
                ac_coefficients(
                    &mut dec,
                    &mut stats.ac[ta],
                    &mut stats.fixed,
                    kx,
                    block,
                    (1, 63, 0),
                )
            }
            Kind::DcFirst => {
                dc_difference(
                    &mut dec,
                    &mut stats.dc[td],
                    &mut predictions[n],
                    dc,
                    differential,
                )?;
                block[0] = (predictions[n].last_dc << scan.al) as i16;
                Ok(())
            }
            Kind::DcRefine => {
                if dec.decode(&mut stats.fixed) == 1 {
                    block[0] |= 1 << scan.al;
                }
                Ok(())
            }
            Kind::AcFirst => {
                let kx = conditioning.ac[ta];
                ac_coefficients(
                    &mut dec,
                    &mut stats.ac[ta],
                    &mut stats.fixed,
                    kx,
                    block,
                    band,
                )
            }
            Kind::AcRefine => ac_refine(&mut dec, &mut stats.ac[ta], &mut stats.fixed, block, band),
            Kind::Lossless => unreachable!("a lossless scan has no blocks"),
        }
    })?;
    let (_, after) = dec.next_marker()?;
    Ok(after - 2)
}

/// The SOF11 model for one DC conditioning table. The 25 sign and
/// zero contexts each have four bins. Each magnitude context has 15
/// bins for the category and 15 for the remaining bits.
#[derive(Clone, Copy, Default)]
struct LosslessStatistics {
    sign_zero: [[u8; 4]; 25],
    magnitude: [[u8; 30]; 2],
}

fn lossless_class(difference: i32, l: u8, u: u8) -> usize {
    let magnitude = difference.abs();
    let category = if magnitude <= (1 << l) >> 1 {
        0
    } else if magnitude <= 1 << u {
        1
    } else {
        2
    };
    (2 + difference.signum() * category) as usize
}

fn lossless_magnitude(dec: &mut Decoder, bins: &mut [u8; 30]) -> Result<i32> {
    let (categories, remaining) = bins.split_at_mut(15);
    for (category, bin) in categories.iter_mut().enumerate() {
        if dec.decode(bin) == 0 {
            let mut value = 1;
            for _ in 0..category {
                value = (value << 1) | dec.decode(&mut remaining[category]) as i32;
            }
            return Ok(value + 1);
        }
    }
    Err(magnitude_overflow())
}

impl LosslessStatistics {
    fn difference(
        &mut self,
        dec: &mut Decoder,
        left: i32,
        above: i32,
        (l, u): (u8, u8),
    ) -> Result<i32> {
        let sign_context = lossless_class(left, l, u) * 5 + lossless_class(above, l, u);
        let [nonzero, sign, positive, negative] = &mut self.sign_zero[sign_context];
        if dec.decode(nonzero) == 0 {
            return Ok(0);
        }
        let negative_difference = dec.decode(sign) == 1;
        let above_one = if negative_difference {
            negative
        } else {
            positive
        };
        let magnitude = if dec.decode(above_one) == 0 {
            1
        } else {
            let group = usize::from(above.abs() > 1 << u);
            lossless_magnitude(dec, &mut self.magnitude[group])?
        };
        Ok(if negative_difference {
            -magnitude
        } else {
            magnitude
        })
    }
}

/// Decodes a lossless arithmetic scan into the same sample planes as SOF3.
pub(super) fn decode_lossless_scan(
    data: &[u8],
    pos: usize,
    frame: &mut Frame,
    conditioning: &Conditioning,
    scan: &Scan,
    restart_interval: usize,
) -> Result<usize> {
    use super::lossless;

    let (width, height) = (frame.width as usize, frame.height as usize);
    lossless::check_restart_interval(restart_interval, width)?;
    let initial = lossless::initial_prediction(frame.precision, scan.al);
    let mut dec = Decoder::new(data, pos);
    let mut statistics = [LosslessStatistics::default(); 4];
    let mut above = vec![vec![0; width]; scan.components.len()];
    let mut first_row = 0;

    for y in 0..height {
        let row_start = y * width;
        if restart_interval > 0 && y > 0 && row_start.is_multiple_of(restart_interval) {
            let expected = 0xd0 + ((row_start / restart_interval - 1) % 8) as u8;
            let (marker, after) = dec.next_marker()?;
            if marker != expected {
                return Err(super::unexpected_marker(marker, expected));
            }
            dec = Decoder::new(data, after);
            statistics.fill(LosslessStatistics::default());
            for row in &mut above {
                row.fill(0);
            }
            first_row = y;
        }

        let mut left = [0; 4];
        for x in 0..width {
            for (c, &(index, td, _)) in scan.components.iter().enumerate() {
                let td = td.unwrap_or(0);
                let above = &mut above[c][x];
                let difference =
                    statistics[td].difference(&mut dec, left[c], *above, conditioning.dc[td])?;
                lossless::reconstruct_sample(
                    &mut frame.components[index].plane,
                    width,
                    (x, y),
                    (scan.ss, first_row, initial),
                    difference,
                );
                left[c] = difference;
                *above = difference;
            }
        }
    }
    lossless::complete_scan(frame, scan);
    let (_, after) = dec.next_marker()?;
    Ok(after - 2)
}
