use super::{D50, ProofProfile};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round};

/// Which relative transform was sampled into a proof LUT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofDirection {
    CmykToXyz,
    XyzToCmyk,
}

/// The encoding of each output channel of a version-1 proof LUT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofSample {
    SignedQ32_32,
    Unsigned16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProofTable {
    pub version: u8,
    pub profile_sha256: [u8; 32],
    /// From outermost to innermost dimension.
    pub axes: &'static [u8],
    pub points: &'static [u8],
    pub direction: ProofDirection,
    pub sample: ProofSample,
    /// Consecutive output channels at each point, in little-endian order.
    pub bytes: Vec<u8>,
}

/// Selects the paper and black simulation for the calibrated XYZ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Simulation {
    pub paper_white: bool,
    pub black_ink: bool,
}

pub(crate) struct Calibration {
    black: Option<[Fixed; 3]>,
    paper: Option<[Fixed; 3]>,
}

impl Calibration {
    pub(crate) fn apply(&self, xyz: [Fixed; 3]) -> Result<[Fixed; 3]> {
        let mut out = xyz;
        if let Some(black) = self.black {
            for i in 0..3 {
                let p = xyz[i].checked_sub(black[i])?;
                let range = D50[i].checked_sub(black[i])?;
                // Keep a single rounding of the product/quotient.
                out[i] = Fixed::from_wide(div_round(
                    i128::from(p.raw()) * i128::from(D50[i].raw()),
                    i128::from(range.raw()),
                ))?;
            }
        }
        if let Some(paper) = self.paper {
            for i in 0..3 {
                out[i] = Fixed::from_wide(div_round(
                    i128::from(xyz[i].raw()) * i128::from(paper[i].raw()),
                    i128::from(D50[i].raw()),
                ))?;
            }
        }
        Ok(out)
    }
}

impl ProofProfile {
    /// Uses the source ICC grid to produce the version-1 preview table.
    pub fn lookup_table(&self, direction: ProofDirection) -> Result<ProofTable> {
        let (axes, points, sample, bytes) = match direction {
            ProofDirection::CmykToXyz => {
                let mut bytes = Vec::with_capacity(17usize.pow(4) * 3 * 8);
                for index in 0..17usize.pow(4) {
                    if index % 256 == 0 {
                        crate::stop::check()?;
                    }
                    let input = coordinates::<4>(index, 17, Fixed::ONE);
                    for value in self.cmyk_fixed_to_xyz(input)? {
                        bytes.extend(value.raw().to_le_bytes());
                    }
                }
                (
                    b"CMYK" as &[u8],
                    &[17u8; 4] as &[u8],
                    ProofSample::SignedQ32_32,
                    bytes,
                )
            }
            ProofDirection::XyzToCmyk => {
                let mut bytes = Vec::with_capacity(33usize.pow(3) * 4 * 2);
                let max = Fixed::from_raw((65535i64 << 32) / 32768);
                for index in 0..33usize.pow(3) {
                    if index % 256 == 0 {
                        crate::stop::check()?;
                    }
                    let input = coordinates::<3>(index, 33, max);
                    for value in self.xyz_to_cmyk(input)? {
                        bytes.extend(value.to_le_bytes());
                    }
                }
                (
                    b"XYZ" as &[u8],
                    &[33u8; 3] as &[u8],
                    ProofSample::Unsigned16,
                    bytes,
                )
            }
        };
        Ok(ProofTable {
            version: 1,
            profile_sha256: self.sha256,
            axes,
            points,
            direction,
            sample,
            bytes,
        })
    }

    pub(crate) fn black_point(&self) -> Result<[Fixed; 3]> {
        let inks = self.xyz_to_cmyk([Fixed::ZERO; 3])?;
        let black = self.cmyk_to_xyz(inks)?;
        if black
            .into_iter()
            .zip(D50)
            .any(|(black, white)| black >= white)
        {
            return Err(Error::new(
                "the proof ICC black point is at or above the PCS white",
            ));
        }
        Ok(black)
    }

    pub(crate) fn usable_media_white(&self) -> Option<[Fixed; 3]> {
        self.media_white
            .filter(|paper| paper.iter().all(|&value| value > Fixed::ZERO))
    }

    pub(crate) fn calibration(
        &self,
        simulation: Simulation,
        explicit_paper: Option<[Fixed; 3]>,
    ) -> Result<Calibration> {
        let black = self.black_point()?;
        let paper = if let Some(paper) = explicit_paper {
            if paper.iter().any(|&component| component <= Fixed::ZERO) {
                return Err(Error::new(
                    "each explicit paper white component must be positive",
                ));
            }
            Some(paper)
        } else if simulation.paper_white {
            Some(
                self.usable_media_white()
                    .ok_or_else(|| Error::new("the proof ICC profile has no usable media white"))?,
            )
        } else {
            None
        };
        let black = (!simulation.black_ink && paper.is_none()).then_some(black);
        Ok(Calibration { black, paper })
    }
}

fn coordinates<const N: usize>(mut index: usize, points: usize, max: Fixed) -> [Fixed; N] {
    let mut out = [Fixed::ZERO; N];
    for value in out.iter_mut().rev() {
        let digit = index % points;
        index /= points;
        let raw = div_round(i128::from(max.raw()) * digit as i128, (points - 1) as i128);
        *value = Fixed::from_raw(raw as i64);
    }
    out
}
