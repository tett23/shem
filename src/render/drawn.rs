//! The record of the glyphs drawn by Unicode, for the tests of
//! docs/adr/0077: the warning of the substitute, the glyph ID, and the
//! origin of the glyph in device space in 1/64 pixel.

use std::cell::RefCell;

use super::text_context::sixty_fourths;
use crate::fixed::{Fixed, Matrix};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drawn {
    pub warning: String,
    pub gid: u16,
    pub x: i64,
    pub y: i64,
}

thread_local! {
    static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn record(warning: &str, gid: u16, glyph_to_device: Matrix) {
    let (x, y) = glyph_to_device
        .apply(Fixed::ZERO, Fixed::ZERO)
        .unwrap_or((Fixed::ZERO, Fixed::ZERO));
    DRAWN.with(|d| {
        d.borrow_mut().push(Drawn {
            warning: warning.to_string(),
            gid,
            x: sixty_fourths(x),
            y: sixty_fourths(y),
        })
    });
}

/// The glyphs drawn by Unicode in this thread since the last call.
pub(crate) fn take() -> Vec<Drawn> {
    DRAWN.with(|d| std::mem::take(&mut *d.borrow_mut()))
}
