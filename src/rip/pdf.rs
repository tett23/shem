use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use crate::error::{Error, Result};
use crate::pdf::{Document, Page, PageBox};
use crate::render::{PageGeometry, Planar, Session, catalog_output_profile};
use crate::rip_input::{digest, pdfx4};

use super::{PageTiffs, PdfX4Screening, Plane, PlateFile, TiffJob, Tile};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RipMode {
    #[default]
    Pdf,
    PdfX4,
}

#[derive(Clone, Copy, Default)]
pub struct PdfRipOptions<'a> {
    pub mode: RipMode,
    pub page_box: PageBox,
    /// An optional CMYK output profile supplied as bytes.
    pub profile: Option<&'a [u8]>,
}

pub(crate) enum ProductionFailure {
    Rip(Error),
    Delivery(Error),
}

impl ProductionFailure {
    pub(crate) fn error(&self) -> &Error {
        match self {
            Self::Rip(error) | Self::Delivery(error) => error,
        }
    }
}

impl From<Error> for ProductionFailure {
    fn from(error: Error) -> Self {
        Self::Rip(error)
    }
}

impl TiffJob {
    /// Separates the PDF and returns the complete document's TIFF data.
    /// No page is returned if a later page or delivery check fails.
    pub fn render_pdf(
        &self,
        pdf: &[u8],
        plates_json: Option<&[u8]>,
        options: PdfRipOptions<'_>,
    ) -> Result<Vec<PageTiffs>> {
        let (doc, pages) = {
            let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::PdfParse);
            let doc = Document::parse(pdf)?;
            let pages = doc.pages_with_box(NonZeroUsize::MIN, options.page_box)?;
            (doc, pages)
        };
        crate::profile::set_pages(pages.len());
        if options.mode == RipMode::PdfX4 {
            let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::CheckPages);
            if let Some(error) = pdfx4::inspect_pages(&doc, &pages).rejection() {
                return Err(error);
            }
        }
        let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::Rip);
        self.render_pdf_checked(pdf, plates_json, options, &doc, &pages, |_, _, _| Ok(()))
            .map_err(|failure| match failure {
                ProductionFailure::Rip(error) | ProductionFailure::Delivery(error) => error,
            })
    }

    /// Produces TIFFs after the caller has applied any input conformance gate.
    pub(crate) fn render_pdf_checked(
        &self,
        pdf: &[u8],
        plates_json: Option<&[u8]>,
        options: PdfRipOptions<'_>,
        doc: &Document,
        pages: &[Page],
        mut observe: impl FnMut(&Planar, &PageGeometry, crate::rip_input::Digest) -> Result<()>,
    ) -> std::result::Result<Vec<PageTiffs>, ProductionFailure> {
        let plates = plates_json
            .map(PlateFile::parse)
            .transpose()
            .map_err(ProductionFailure::Delivery)?;
        if plates
            .as_ref()
            .is_some_and(|plates| plates.pdf_sha256 != digest(pdf))
        {
            return Err(ProductionFailure::Delivery(Error::new(
                "plates.json PDF SHA-256 does not match the input PDF",
            )));
        }
        if pages.is_empty() {
            return Err(Error::new("the production PDF has no pages").into());
        }
        self.check_delivery().map_err(ProductionFailure::Delivery)?;
        let input = pdfx4::check_production(doc, pages)?;
        let has_finishes = if let Some(plates) = &plates {
            if plates.plates.keys().ne(input.spots.keys()) {
                return Err(ProductionFailure::Delivery(Error::new(
                    "plates.json and PDF spot plate names must match",
                )));
            }
            for (name, tint) in &input.spots {
                if tint.plate_alternate()? != plates.plates[name].cmyk {
                    return Err(ProductionFailure::Delivery(Error::new(format!(
                        "plates.json alternate does not match PDF plate {}",
                        String::from_utf8_lossy(name)
                    ))));
                }
            }
            plates.plates.values().any(|plate| plate.role.rejects_all())
        } else {
            if !input.spots.is_empty() {
                return Err(ProductionFailure::Delivery(Error::new(
                    "plates.json is required for PDF spot plates",
                )));
            }
            false
        };
        let unprinted = plates.as_ref().map_or_else(Vec::new, PlateFile::unprinted);
        if let Some(plate) = unprinted.iter().find(|plate| {
            self.plates.contains_key(&plate.name) || self.delivery.contains_key(&plate.name)
        }) {
            return Err(ProductionFailure::Delivery(Error::new(format!(
                "the job has plate {} ({}), which is not printed",
                String::from_utf8_lossy(&plate.name),
                plate.role.name()
            ))));
        }
        let unprinted_names: BTreeSet<_> =
            unprinted.iter().map(|plate| plate.name.clone()).collect();
        let specified_output = (options.mode == RipMode::PdfX4)
            .then(|| catalog_output_profile(doc))
            .transpose()?;
        if let (Some(catalog), Some(explicit)) = (specified_output.as_deref(), options.profile)
            && catalog != explicit
        {
            return Err(Error::new(
                "PDF/X-4 RIP cannot replace the Catalog output profile with an explicit profile",
            )
            .into());
        }
        let output_profile = specified_output.as_deref().or(options.profile);
        let settings = PdfX4Screening {
            embedded_halftone: input.embedded_halftone,
            ..PdfX4Screening::default()
        };
        let session = Session::from_pages(doc, pages, self.dpi);
        (0..session.page_count())
            .map(|page| {
                let (mut planar, geometry, profile) = session.render_rip_page(
                    page,
                    output_profile,
                    &input.spots,
                    has_finishes,
                    &unprinted_names,
                )?;
                observe(&planar, &geometry, profile)?;
                planar
                    .planes
                    .retain(|plane| !unprinted_names.contains(&plane.name));
                let width = u32::try_from(geometry.width).map_err(|_| Error::overflow())?;
                let height = u32::try_from(geometry.height).map_err(|_| Error::overflow())?;
                let tiles: Vec<_> = planar
                    .planes
                    .iter()
                    .map(|plane| {
                        [Tile {
                            x: 0,
                            y: 0,
                            width,
                            height,
                            samples: &plane.samples,
                        }]
                    })
                    .collect();
                let planes: Vec<_> = planar
                    .planes
                    .iter()
                    .zip(&tiles)
                    .map(|(plane, tiles)| Plane {
                        name: &plane.name,
                        tiles,
                    })
                    .collect();
                self.encode_page(geometry.page, width, height, &planes, Some(&settings))
                    .map(|tiffs| PageTiffs {
                        unprinted: unprinted.clone(),
                        ..tiffs
                    })
                    .map_err(|error| ProductionFailure::Rip(error.at_page(geometry.page)))
            })
            .collect()
    }
}
