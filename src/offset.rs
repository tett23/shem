//! Exact offset-printing checks on contone process samples, screen cells,
//! and matched measurement records (docs/adr/0093).

mod ink;
mod measurement;
mod rational;
mod ruling;

pub use ink::{
    CompleteInk, CustomerLimit, Ink, InkTile, Location, Press, PressConditions, Stock, Totals,
    check_ink,
};
pub use measurement::{Basis, BasisField, MeasurementCheck, Metric, Observation, Target};
pub use rational::Rational;
pub use ruling::{LineRange, ScreenCheck, ScreenTarget, check_screens};

#[cfg(test)]
mod tests;
