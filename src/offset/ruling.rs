use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::rip::Screen;

use super::Rational;

/// An inclusive range in lines per inch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    min_lpi: Rational,
    max_lpi: Rational,
}

impl LineRange {
    pub fn lpi(min_lpi: Rational, max_lpi: Rational) -> Result<Self> {
        if min_lpi <= Rational::ZERO || max_lpi < min_lpi {
            return Err(Error::new(
                "screen ruling range must be positive and ordered",
            ));
        }
        Ok(Self { min_lpi, max_lpi })
    }

    pub fn per_cm(min: Rational, max: Rational) -> Result<Self> {
        Self::lpi(min.times_factor(127, 50)?, max.times_factor(127, 50)?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenTarget {
    Periodic { cell: Screen, range: LineRange },
    NonPeriodic { dot_um: Rational },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCheck {
    WithinRange,
    RulingOutsideRange,
    DifferentCell,
    NonPeriodic,
}

impl ScreenTarget {
    pub fn check(self, actual: Screen, dpi: u32) -> Result<ScreenCheck> {
        if dpi == 0 {
            return Err(Error::new("screen dpi must be positive"));
        }
        let Self::Periodic { cell, range } = self else {
            return Ok(ScreenCheck::NonPeriodic);
        };
        if actual.p == 0 || actual.m == 0 || cell.p == 0 || cell.m == 0 {
            return Err(Error::new("screen p and m must be positive"));
        }
        if cell != actual {
            return Ok(ScreenCheck::DifferentCell);
        }
        let (p, q) = (i128::from(actual.p), i128::from(actual.q));
        let n = p * p + q * q;
        let ruling = i128::from(dpi) * i128::from(actual.m);
        let squared =
            Rational::from_wide(ruling.checked_mul(ruling).ok_or_else(Error::overflow)?, n)?;
        let in_range = (range.min_lpi.square()?..=range.max_lpi.square()?).contains(&squared);
        Ok(if in_range {
            ScreenCheck::WithinRange
        } else {
            ScreenCheck::RulingOutsideRange
        })
    }
}

/// Compares the job's screened plate set with the target set and checks
/// each plate in byte order. Gray TIFF planes do not enter this map.
pub fn check_screens(
    dpi: u32,
    outputs: &BTreeMap<Vec<u8>, Screen>,
    targets: &BTreeMap<Vec<u8>, ScreenTarget>,
) -> Result<BTreeMap<Vec<u8>, ScreenCheck>> {
    if outputs.keys().ne(targets.keys()) {
        return Err(Error::new("screened plate names must match the target set"));
    }
    targets
        .iter()
        .map(|(name, target)| Ok((name.clone(), target.check(outputs[name], dpi)?)))
        .collect()
}
