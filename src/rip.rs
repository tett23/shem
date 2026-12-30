//! Rational Tangent screening and Classic TIFF for a page of contone plates
//! (docs/adr/0087). Output is assembled in memory for whole-page validation.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result};

mod job;
mod pdf;
mod plates;
mod screen;
mod tiff;

pub use job::Job;
pub(crate) use job::screen_cell;
pub(crate) use pdf::ProductionFailure;
pub use pdf::{PdfRipOptions, RipMode};
pub use plates::{PlateFile, PlateInstruction, PlateRole};
pub use screen::{Screen, ScreenCell};

/// The requested output for one plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Screen(Screen),
    Gray(GrayDepth),
}

impl Output {
    fn bits(self) -> u8 {
        match self {
            Self::Screen(_) => 1,
            Self::Gray(GrayDepth::Eight) => 8,
            Self::Gray(GrayDepth::Sixteen) => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrayDepth {
    Eight,
    Sixteen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Group4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub embedded_screen_required: bool,
    pub compression: Compression,
    pub accepted_bits: Vec<u8>,
}

/// Halftone and transfer-function facts collected from the PDF/X-4 input.
/// An embedded halftone is recorded as ignored when the job accepts it.
#[derive(Default)]
pub struct PdfX4Screening<'a> {
    pub embedded_halftone: bool,
    pub halftone_types: &'a [u32],
    pub halftone_name: bool,
    pub transfer_function: bool,
    pub halftone_phase: bool,
    pub non_default_tr2: bool,
}

impl PdfX4Screening<'_> {
    fn check(&self) -> Result<bool> {
        if let Some(kind) = self
            .halftone_types
            .iter()
            .find(|&&kind| matches!(kind, 6 | 10 | 16))
        {
            return Err(Error::new(format!(
                "PDF/X-4 input uses HalftoneType {kind}"
            )));
        }
        for (present, key) in [
            (self.halftone_name, "HalftoneName"),
            (self.transfer_function, "TR"),
            (self.halftone_phase, "HTP"),
            (self.non_default_tr2, "non-Default TR2"),
        ] {
            if present {
                return Err(Error::new(format!("PDF/X-4 input uses {key}")));
            }
        }
        Ok(self.embedded_halftone)
    }
}

/// A rectangle of contone samples in row-major order at a page coordinate.
pub struct Tile<'a> {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub samples: &'a [u16],
}

/// A single contone plane with its decoded PDF name.
pub struct Plane<'a> {
    pub name: &'a [u8],
    pub tiles: &'a [Tile<'a>],
}

/// Output parameters for contone planes that have already been separated.
pub struct TiffJob {
    pub dpi: u32,
    pub plates: BTreeMap<Vec<u8>, Output>,
    pub delivery: BTreeMap<Vec<u8>, Delivery>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PlateTiff {
    pub path: String,
    pub tiff: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PageTiffs {
    pub plates: Vec<PlateTiff>,
    pub ignored_embedded_halftone: bool,
    /// The plates of the job without a TIFF, in byte order of their names.
    pub unprinted: Vec<UnprintedPlate>,
}

/// A plate of lines, such as a die line, which carries no ink (docs/adr/0145).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnprintedPlate {
    pub name: Vec<u8>,
    pub role: PlateRole,
}

impl TiffJob {
    fn check_delivery(&self) -> Result<()> {
        if self.plates.keys().ne(self.delivery.keys()) {
            return Err(Error::new("output and delivery plate names must match"));
        }
        for (name, output) in &self.plates {
            let rules = &self.delivery[name];
            if rules.embedded_screen_required {
                return Err(Error::new("delivery requires an embedded screen"));
            }
            if rules.compression == Compression::Group4 {
                return Err(Error::new("delivery requires Group 4 compression"));
            }
            if !rules.accepted_bits.contains(&output.bits()) {
                return Err(Error::new(format!(
                    "delivery rejects {} bits per sample",
                    output.bits()
                )));
            }
        }
        Ok(())
    }

    /// Encodes every plane in input order using a shared page size and dpi.
    /// Returns only a complete set. Each plane must cover the page exactly.
    pub fn encode_page(
        &self,
        page: usize,
        width: u32,
        height: u32,
        planes: &[Plane<'_>],
        pdfx4: Option<&PdfX4Screening<'_>>,
    ) -> Result<PageTiffs> {
        if page == 0 || width == 0 || height == 0 || self.dpi == 0 {
            return Err(Error::new(
                "TIFF page number, dimensions and dpi must be positive",
            ));
        }
        let ignored_embedded_halftone = pdfx4
            .map(PdfX4Screening::check)
            .transpose()?
            .unwrap_or(false);
        let names: BTreeSet<_> = planes.iter().map(|plane| plane.name).collect();
        if names.is_empty()
            || names.len() != planes.len()
            || names
                .iter()
                .copied()
                .ne(self.plates.keys().map(Vec::as_slice))
            || names
                .iter()
                .copied()
                .ne(self.delivery.keys().map(Vec::as_slice))
        {
            return Err(Error::new(
                "contone, output and delivery plate names must match",
            ));
        }
        self.check_delivery()?;
        let plates = planes
            .iter()
            .map(|plane| {
                let name: String = plane
                    .name
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                Ok(PlateTiff {
                    path: format!("{page}/{name}.tiff"),
                    tiff: tiff::encode(
                        width,
                        height,
                        self.dpi,
                        self.plates[plane.name],
                        plane.tiles,
                    )?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(PageTiffs {
            plates,
            ignored_embedded_halftone,
            unprinted: Vec::new(),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
