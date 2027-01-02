//! Fixed-point soft-proof composition of an already separated page (ADR 0086).

use super::Planar;
use crate::color::{
    D50, DisplaySpace, DisplayTransform, ProofDirection, ProofProfile, ProofTable, Simulation, Tint,
};
use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::transparency::to_fixed;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(super) struct SpotAlternate {
    pub(super) tint: Arc<Tint>,
    pub(super) component: usize,
}

impl SpotAlternate {
    fn xyz(&self, sample: u16, profile: &ProofProfile) -> Result<[Fixed; 3]> {
        self.tint
            .proof_component(self.component, to_fixed(sample), profile)
    }
}

/// A page separated for an output condition, held across preview changes.
pub struct ProofPage {
    planar: Planar,
    profile: ProofProfile,
    spots: BTreeMap<Vec<u8>, SpotAlternate>,
}

/// The opaque RGBA of the selected proof settings.
#[derive(Debug, PartialEq, Eq)]
pub struct ProofImage {
    pub width: usize,
    pub height: usize,
    pub space: DisplaySpace,
    pub rgba: Vec<u8>,
    /// True when the proof uses simulated ink colors for a visible spot plate.
    pub approximates_spots: bool,
}

impl ProofPage {
    pub(super) fn new(
        planar: Planar,
        profile: ProofProfile,
        spots: BTreeMap<Vec<u8>, SpotAlternate>,
    ) -> Self {
        Self {
            planar,
            profile,
            spots,
        }
    }

    pub fn profile_sha256(&self) -> [u8; 32] {
        self.profile.sha256
    }

    /// Whether the selected profile can provide its own paper white.
    pub fn has_media_white(&self) -> bool {
        self.profile.usable_media_white().is_some()
    }

    pub fn planar(&self) -> &Planar {
        &self.planar
    }

    pub(super) fn into_planar(self) -> Planar {
        self.planar
    }

    pub fn lookup_table(&self, direction: ProofDirection) -> Result<ProofTable> {
        self.profile.lookup_table(direction)
    }

    /// Q32.32 preview payload, little-endian. First the black and paper
    /// points, D50 and the row-major display matrices. Then the forward
    /// CLUT, the little-endian u16 reverse CLUT and 257 Q32.32
    /// attenuation triplets per spot in plate order.
    pub(crate) fn preview_data(&self) -> Result<Vec<u8>> {
        let black = self.profile.black_point()?;
        let paper = self.profile.media_white.unwrap_or([Fixed::ZERO; 3]);
        let srgb = DisplayTransform::new(DisplaySpace::Srgb)?;
        let p3 = DisplayTransform::new(DisplaySpace::DisplayP3)?;
        let clut = self.lookup_table(ProofDirection::CmykToXyz)?;
        let reverse = self.lookup_table(ProofDirection::XyzToCmyk)?;
        let mut output = Vec::new();
        let header = 27 * 8 + clut.bytes.len() + reverse.bytes.len();
        let size = self
            .spots
            .len()
            .checked_mul(257 * 3 * 8)
            .and_then(|bytes| header.checked_add(bytes))
            .ok_or_else(Error::overflow)?;
        output
            .try_reserve_exact(size)
            .map_err(|_| Error::new("the proof preview data is too large"))?;
        for value in black
            .into_iter()
            .chain(paper)
            .chain(D50)
            .chain(srgb.0)
            .chain(p3.0)
        {
            output.extend(value.raw().to_le_bytes());
        }
        output.extend(clut.bytes);
        output.extend(reverse.bytes);
        for plane in &self.planar.planes[4..] {
            let alternate = self
                .spots
                .get(&plane.name)
                .ok_or_else(|| Error::new("no soft-proof alternate for a named plate"))?;
            let mut spot = SpotLookup::new(alternate, &self.profile)?;
            for point in 0..=256 {
                let sample = crate::fixed::div_round(point * 65535, 256) as u16;
                for value in spot.factor(sample, &self.profile)? {
                    output.extend(value.raw().to_le_bytes());
                }
            }
        }
        Ok(output)
    }

    /// Evaluates the source ICC tables for an opaque RGBA result. The mask
    /// selects planes by index in the order returned by `planar`.
    pub fn image(
        &self,
        visible: &[bool],
        simulation: Simulation,
        space: DisplaySpace,
    ) -> Result<ProofImage> {
        self.image_with_calibration(visible, simulation, space, None)
    }

    /// Simulates an explicit paper white in normalized CIE XYZ (D50).
    /// The supplied value replaces the profile's media white and keeps its black point.
    pub fn image_with_paper_white(
        &self,
        visible: &[bool],
        xyz_d50: [Fixed; 3],
        space: DisplaySpace,
    ) -> Result<ProofImage> {
        self.image_with_calibration(visible, Simulation::default(), space, Some(xyz_d50))
    }

    fn image_with_calibration(
        &self,
        visible: &[bool],
        simulation: Simulation,
        space: DisplaySpace,
        paper: Option<[Fixed; 3]>,
    ) -> Result<ProofImage> {
        let page = &self.planar;
        if visible.len() != page.planes.len() {
            return Err(Error::new("a soft-proof mask needs one setting per plate"));
        }
        let sim = self.profile.calibration(simulation, paper)?;
        let color = DisplayTransform::new(space)?;
        let mut spots: Vec<_> = page.planes[4..]
            .iter()
            .zip(&visible[4..])
            .filter(|(_, show)| **show)
            .map(|(plane, _)| {
                let alternate = self
                    .spots
                    .get(&plane.name)
                    .ok_or_else(|| Error::new("no soft-proof alternate for a named plate"))?;
                Ok((plane, SpotLookup::new(alternate, &self.profile)?))
            })
            .collect::<Result<_>>()?;
        let mut rgba = Vec::new();
        let pixels = page.width * page.height;
        rgba.try_reserve_exact(4 * pixels)
            .map_err(|_| Error::new("the proof image is too large"))?;
        let mut process = BTreeMap::new();
        for i in 0..pixels {
            if i % 1024 == 0 {
                crate::stop::check()?;
            }
            let cmyk = [0, 1, 2, 3].map(|k| {
                if visible[k] {
                    page.planes[k].samples[i]
                } else {
                    0
                }
            });
            let mut xyz = match process.get(&cmyk) {
                Some(&xyz) => xyz,
                None => {
                    let xyz = self.profile.cmyk_to_xyz(cmyk)?;
                    if process.len() < 65536 {
                        process.insert(cmyk, xyz);
                    }
                    xyz
                }
            };
            for (plane, lookup) in &mut spots {
                let factor = lookup.factor(plane.samples[i], &self.profile)?;
                for (value, factor) in xyz.iter_mut().zip(factor) {
                    *value = value.checked_mul(factor)?;
                }
            }
            rgba.extend(color.rgb(sim.apply(xyz)?)?);
            rgba.push(255);
        }
        Ok(ProofImage {
            width: page.width,
            height: page.height,
            space,
            rgba,
            approximates_spots: !spots.is_empty(),
        })
    }
}

struct SpotLookup<'a> {
    alternate: &'a SpotAlternate,
    untinted: [Fixed; 3],
    factors: BTreeMap<u16, [Fixed; 3]>,
}

impl<'a> SpotLookup<'a> {
    fn new(alternate: &'a SpotAlternate, profile: &ProofProfile) -> Result<Self> {
        let untinted = alternate.xyz(0, profile)?;
        if untinted.iter().any(|&value| value <= Fixed::ZERO) {
            return Err(Error::new(
                "a soft-proof spot alternate has a nonpositive white",
            ));
        }
        Ok(Self {
            alternate,
            untinted,
            factors: BTreeMap::new(),
        })
    }

    fn factor(&mut self, sample: u16, profile: &ProofProfile) -> Result<[Fixed; 3]> {
        if sample == 0 {
            return Ok([Fixed::ONE; 3]);
        }
        if let Some(&factor) = self.factors.get(&sample) {
            return Ok(factor);
        }
        let mut xyz = self.alternate.xyz(sample, profile)?;
        for (value, untinted) in xyz.iter_mut().zip(self.untinted) {
            *value = value.checked_div(untinted)?.clamp(Fixed::ZERO, Fixed::ONE);
        }
        self.factors.insert(sample, xyz);
        Ok(xyz)
    }
}
