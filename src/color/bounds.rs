//! Bounds of the 8-bit colors of a color space over ranges of its
//! components.

use super::{ColorSpace, Colorants, Device, Rendering, Tint, component};
use crate::fixed::Fixed;
use crate::fixed::bounds::Bounds;

/// The least and the greatest value of each of red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbBounds {
    pub lo: [u8; 3],
    pub hi: [u8; 3],
}

impl RgbBounds {
    /// The color, if every value of the ranges has the same one.
    pub fn constant(self) -> Option<[u8; 3]> {
        (self.lo == self.hi).then_some(self.lo)
    }
}

impl ColorSpace {
    /// The bounds of [`ColorSpace::rgb_with`] over ranges of the
    /// components; none if they are not known, or if a color may be an
    /// error.
    pub fn rgb_bounds(&self, values: &[Bounds], rendering: Rendering) -> Option<RgbBounds> {
        match self {
            ColorSpace::Device(d) => Some(d.rgb_bounds(values)),
            ColorSpace::Icc(p) => p.rgb_bounds(values, rendering),
            ColorSpace::Separation(t) | ColorSpace::DeviceN(t) => t.rgb_bounds(values, rendering),
            ColorSpace::Cie(_) | ColorSpace::Indexed(_) => None,
        }
    }
}

impl Device {
    /// Gray and RGB rise with their components, and CMYK falls.
    fn rgb_bounds(self, values: &[Bounds]) -> RgbBounds {
        let mut ends = [Fixed::ZERO; 4];
        let mut at = |end: fn(&Bounds) -> Fixed| {
            ends.iter_mut()
                .zip(values)
                .for_each(|(out, bounds)| *out = end(bounds));
            self.rgb(&ends)
        };
        let (a, b) = (at(|v| v.lo), at(|v| v.hi));
        match self {
            Device::Gray | Device::Rgb => RgbBounds { lo: a, hi: b },
            Device::Cmyk => RgbBounds { lo: b, hi: a },
        }
    }
}

impl Tint {
    fn rgb_bounds(&self, values: &[Bounds], rendering: Rendering) -> Option<RgbBounds> {
        let &[value] = values else {
            return None;
        };
        if self.colorants == Colorants::All {
            let gray = |tint: Fixed| component(Fixed::from_raw(Fixed::ONE.raw() - tint.raw()));
            let tint = value.clamp(Fixed::ZERO, Fixed::ONE);
            return Some(RgbBounds {
                lo: [gray(tint.hi); 3],
                hi: [gray(tint.lo); 3],
            });
        }
        self.alternate
            .rgb_bounds(&self.function.bounds(value)?, rendering)
    }
}

#[cfg(test)]
mod tests;
