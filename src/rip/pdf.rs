use std::num::NonZeroUsize;

use crate::error::{Error, Result};
use crate::pdf::{Document, PageBox};
use crate::render::{PageGeometry, Planar, Session};
use crate::rip_input::{digest, pdfx4};

use super::{PageTiffs, PdfX4Screening, Plane, PlateFile, PlateRole, TiffJob, Tile};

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

impl TiffJob {
    /// Separates the PDF and returns the complete document's TIFF data.
    /// No page is returned if a later page or delivery check fails.
    pub fn render_pdf(
        &self,
        pdf: &[u8],
        plates_json: Option<&[u8]>,
        options: PdfRipOptions<'_>,
    ) -> Result<Vec<PageTiffs>> {
        self.render_pdf_with(pdf, plates_json, options, |_, _, _| Ok(()))
    }

    pub(crate) fn render_pdf_with(
        &self,
        pdf: &[u8],
        plates_json: Option<&[u8]>,
        options: PdfRipOptions<'_>,
        mut observe: impl FnMut(&Planar, &PageGeometry, crate::rip_input::Digest) -> Result<()>,
    ) -> Result<Vec<PageTiffs>> {
        let plates = plates_json.map(PlateFile::parse).transpose()?;
        if plates
            .as_ref()
            .is_some_and(|plates| plates.pdf_sha256 != digest(pdf))
        {
            return Err(Error::new(
                "plates.json PDF SHA-256 does not match the input PDF",
            ));
        }
        let doc = Document::parse(pdf)?;
        let pages = doc.pages_with_box(NonZeroUsize::MIN, options.page_box)?;
        if pages.is_empty() {
            return Err(Error::new("the production PDF has no pages"));
        }
        let is_pdfx4 = options.mode == RipMode::PdfX4;
        let input = pdfx4::check_production(&doc, &pages, is_pdfx4)?;
        if let Some(issue) = input.issues.first() {
            return Err(Error::new(format!("PDF/X-4 input uses {:?}", issue.rule))
                .at_page(issue.page)
                .at_object(issue.object));
        }
        let has_finishes = if let Some(plates) = &plates {
            if plates.plates.keys().ne(input.spots.keys()) {
                return Err(Error::new(
                    "plates.json and PDF spot plate names must match",
                ));
            }
            for (name, tint) in &input.spots {
                if tint.plate_alternate()? != plates.plates[name].cmyk {
                    return Err(Error::new(format!(
                        "plates.json alternate does not match PDF plate {}",
                        String::from_utf8_lossy(name)
                    )));
                }
            }
            plates
                .plates
                .values()
                .any(|plate| plate.role != PlateRole::Spot)
        } else {
            if !input.spots.is_empty() {
                return Err(Error::new("plates.json is required for PDF spot plates"));
            }
            false
        };
        let settings = PdfX4Screening {
            embedded_halftone: input.embedded_halftone,
            ..PdfX4Screening::default()
        };
        let session = Session::from_pages(&doc, &pages, self.dpi);
        (0..session.page_count())
            .map(|page| {
                let (planar, geometry, profile) =
                    session.render_rip_page(page, options.profile, &input.spots, has_finishes)?;
                observe(&planar, &geometry, profile)?;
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
                self.encode_page(
                    geometry.page,
                    width,
                    height,
                    &planes,
                    is_pdfx4.then_some(&settings),
                )
                .map_err(|error| error.at_page(geometry.page))
            })
            .collect()
    }
}
