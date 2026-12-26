//! The colors of a shading over the values of its one parameter.
//!
//! The range of the parameter is cut into equal cells. A cell whose bounds
//! prove that every value in it has one color keeps that color; in the
//! others, and wherever there is no proof, each value is computed. The
//! colors are the same as without the table.

use crate::error::Result;
use crate::fixed::Fixed;
use crate::fixed::bounds::Bounds;

/// The most cells, and the fewest, as powers of two.
const MOST_BITS: u32 = 16;
const FEWEST_BITS: u32 = 12;
/// The pixels for a cell: with fewer, the proofs cost more than the colors
/// that they save, and with more, too few cells have one color.
const PIXELS_PER_CELL: usize = 32;

/// The fields of a cell in 64 bits; an empty cell is 0, so that the pages
/// of memory of the cells never used are never touched.
const RGB_BITS: u32 = 24;
const STATE_BITS: u32 = 2;
const OFFSET_BITS: u32 = 64 - RGB_BITS - STATE_BITS;

/// What is known of a cell.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Empty,
    /// The color of one value.
    One,
    /// The color of one value, where the proof failed.
    Mixed,
    /// The color of every value.
    Constant,
}

impl State {
    fn of(cell: u64) -> State {
        match (cell >> RGB_BITS) & 3 {
            0 => State::Empty,
            1 => State::One,
            2 => State::Mixed,
            _ => State::Constant,
        }
    }
}

fn pack(state: State, offset: u64, [r, g, b]: [u8; 3]) -> u64 {
    offset << (RGB_BITS + STATE_BITS)
        | (state as u64) << RGB_BITS
        | u64::from(r) << 16
        | u64::from(g) << 8
        | u64::from(b)
}

fn color_of(cell: u64) -> [u8; 3] {
    [(cell >> 16) as u8, (cell >> 8) as u8, cell as u8]
}

pub(super) struct Table {
    range: Bounds,
    /// The size of a cell, in units of 2^-32, as a power of two.
    shift: u32,
    cells: Vec<u64>,
}

impl Table {
    /// A table of the values of `range` for up to `pixels` lookups, whose size
    /// follows the pixels. None if the range is too wide for a cell to hold.
    pub(super) fn new(range: Bounds, pixels: usize) -> Option<Table> {
        let bits = (usize::BITS - (pixels / PIXELS_PER_CELL).leading_zeros())
            .clamp(FEWEST_BITS, MOST_BITS);
        let width = range.hi.raw().abs_diff(range.lo.raw());
        let shift = (u64::BITS - width.saturating_sub(1).leading_zeros()).saturating_sub(bits);
        (shift <= OFFSET_BITS).then(|| Table {
            range,
            shift,
            cells: vec![0; (width >> shift) as usize + 1],
        })
    }

    /// The color of a value: `exact` gives it, and `proof` the color of all
    /// the values of a range if they have one.
    ///
    /// A cell is proven at its second value, since a proof costs about two
    /// colors: the values of a gradient along the rows or the columns
    /// repeat, and need none.
    pub(super) fn color(
        &mut self,
        value: Fixed,
        exact: impl FnOnce(Fixed) -> Result<[u8; 3]>,
        proof: impl FnOnce(Bounds) -> Option<[u8; 3]>,
    ) -> Result<[u8; 3]> {
        if value < self.range.lo || value > self.range.hi {
            return exact(value);
        }
        let from_low = value.raw().abs_diff(self.range.lo.raw());
        let index = (from_low >> self.shift) as usize;
        let offset = from_low & ((1 << self.shift) - 1);
        let cell = self.cells[index];
        let same = cell >> (RGB_BITS + STATE_BITS) == offset;
        let state = match State::of(cell) {
            State::Constant => return Ok(color_of(cell)),
            State::One | State::Mixed if same => return Ok(color_of(cell)),
            State::Empty => State::One,
            State::Mixed => State::Mixed,
            State::One => {
                let low = value.raw() - offset as i64;
                let high = low.saturating_add((1 << self.shift) - 1);
                let cell = Bounds {
                    lo: Fixed::from_raw(low),
                    hi: Fixed::from_raw(high).min(self.range.hi),
                };
                if let Some(rgb) = proof(cell) {
                    self.cells[index] = pack(State::Constant, 0, rgb);
                    return Ok(rgb);
                }
                State::Mixed
            }
        };
        let rgb = exact(value)?;
        self.cells[index] = pack(state, offset, rgb);
        Ok(rgb)
    }
}

#[cfg(test)]
mod tests;
