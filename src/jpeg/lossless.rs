//! The lossless process of JPEG (T.81 Annex H) with Huffman coding:
//! the differences of the samples from their predictions, written again
//! from libjpeg-turbo's `jdlhuff.c` and `jdlossls.c` (docs/adr/0068).
//!
//! Every component has the sampling factors 1 × 1, so that an MCU is a
//! sample of each component of the scan, at one position of the image.

use super::{BitReader, Frame, Scan, Tables, corrupt, unsupported};
use crate::error::Result;

/// The prediction of a sample from its neighbours `ra` (left), `rb`
/// (above) and `rc` (above left) by the predictor `psv` (T.81 Table
/// H.1), as `jlossls.h` computes them.
fn predict(psv: usize, ra: i32, rb: i32, rc: i32) -> i32 {
    match psv {
        1 => ra,
        2 => rb,
        3 => rc,
        4 => ra + rb - rc,
        5 => ra + ((rb - rc) >> 1),
        6 => rb + ((ra - rc) >> 1),
        _ => (ra + rb) >> 1,
    }
}

/// Decodes the difference of a sample (T.81 H.1.2.2): a category `s` of
/// the DC table and `s` bits, the category 16 being 32768 without bits.
fn difference(input: &mut BitReader, table: &super::Huffman) -> Result<i32> {
    match table.decode(input)? {
        0 => Ok(0),
        16 => Ok(32768),
        s if s < 16 => input.receive_extend(u32::from(s)),
        s => Err(corrupt(format!("difference category {s}"))),
    }
}

/// Decodes the Huffman-coded data of a lossless scan that starts at
/// `pos` into the planes of its components, and returns the position of
/// the marker after it.
pub(super) fn decode_scan(
    data: &[u8],
    pos: usize,
    frame: &mut Frame,
    tables: &Tables,
    scan: &Scan,
    restart_interval: usize,
) -> Result<usize> {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (psv, pt) = (scan.ss, scan.al);
    check_restart_interval(restart_interval, width)?;
    let initial = initial_prediction(frame.precision, pt);
    let mut input = BitReader::new(data, pos);
    // The first row of the scan or of the restart interval.
    let mut first_row = 0usize;
    for m in 0..width * height {
        if restart_interval > 0 && m > 0 && m % restart_interval == 0 {
            let (marker, after) = input.marker()?;
            let expected = 0xD0 + ((m / restart_interval - 1) % 8) as u8;
            if marker != expected {
                return Err(super::unexpected_marker(marker, expected));
            }
            input = BitReader::new(data, after);
            first_row = m / width;
        }
        let (x, y) = (m % width, m / width);
        for &(index, td, _) in &scan.components {
            let table = td
                .and_then(|t| tables.dc[t].as_ref())
                .ok_or_else(|| corrupt("no Huffman table for the scan"))?;
            let diff = difference(&mut input, table)?;
            reconstruct_sample(
                &mut frame.components[index].plane,
                width,
                (x, y),
                (psv, first_row, initial),
                diff,
            );
        }
    }
    complete_scan(frame, scan);
    let (_, after) = input.marker()?;
    Ok(after - 2)
}

pub(super) fn check_restart_interval(interval: usize, width: usize) -> Result<()> {
    if !interval.is_multiple_of(width) {
        return Err(unsupported(
            "lossless restart interval that is not a number of rows",
        ));
    }
    Ok(())
}

pub(super) fn initial_prediction(precision: u8, point_transform: u32) -> i32 {
    1i32 << (u32::from(precision) - point_transform - 1)
}

pub(super) fn reconstruct_sample(
    plane: &mut [u16],
    width: usize,
    (x, y): (usize, usize),
    (psv, first_row, initial): (usize, usize, i32),
    difference: i32,
) {
    if psv == 0 {
        plane[y * width + x] = difference as u16;
        return;
    }
    let at = |x: usize, y: usize| i32::from(plane[y * width + x]);
    let prediction = match (y == first_row, x == 0) {
        (true, true) => initial,
        (true, false) => at(x - 1, y),
        (false, true) => at(x, y - 1),
        (false, false) => predict(psv, at(x - 1, y), at(x, y - 1), at(x - 1, y - 1)),
    };
    plane[y * width + x] = (prediction + difference) as u16;
}

pub(super) fn complete_scan(frame: &mut Frame, scan: &Scan) {
    for &(index, _, _) in &scan.components {
        let component = &mut frame.components[index];
        component.point_transform = scan.al;
        component.scanned = true;
    }
}
