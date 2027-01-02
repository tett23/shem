use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, div_round};
use crate::pdf::{Document, Page};

/// The canvas dimensions and initial transformation shared by page rendering
/// and the geometry-v1 metadata (docs/adr/0088).
pub(crate) struct PageLayout {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) ctm: Matrix,
}

impl PageLayout {
    pub(crate) fn dimensions(
        rendering_box: &[Fixed; 4],
        rotate: u16,
        user_unit: Fixed,
        dpi: u32,
    ) -> Result<(usize, usize)> {
        let (width, height) = super::page_size_with_unit(rendering_box, dpi, user_unit)?;
        Ok(if matches!(rotate, 90 | 270) {
            (height, width)
        } else {
            (width, height)
        })
    }

    pub(crate) fn new(page: &Page, dpi: u32) -> Result<Self> {
        let (width, height) =
            Self::dimensions(&page.rendering_box, page.rotate, page.user_unit, dpi)?;
        let ctm = super::page_matrix(page.rendering_box, dpi, page.user_unit, page.rotate)?;
        Ok(Self { width, height, ctm })
    }
}

/// The geometry-v1 metadata of a rendered page (docs/adr/0088).
#[derive(Debug, PartialEq, Eq)]
pub struct PageGeometry {
    /// Lowercase SHA-256 of the original PDF bytes.
    pub pdf_sha256: String,
    /// The one-based page number in that PDF.
    pub page: usize,
    pub width: usize,
    pub height: usize,
    /// The selected rectangle, [left, bottom, right, top] in default PDF user space.
    pub bounds: [Fixed; 4],
    pub user_unit: Fixed,
    pub dpi: u32,
    /// Clockwise page rotation in degrees.
    pub rotate: u16,
    ctm: Matrix,
    device_bounds: [(Fixed, Fixed); 2],
}

impl PageGeometry {
    pub(crate) fn new(doc: &Document, page: &Page, dpi: u32, layout: PageLayout) -> Result<Self> {
        let PageLayout { width, height, ctm } = layout;
        if ctm.a == Fixed::ZERO && ctm.b == Fixed::ZERO {
            return Err(Error::new("singular page transformation"));
        }
        let bounds = page.rendering_box;
        let [left, bottom, right, top] = bounds;
        // A quarter turn maps these opposite corners to opposite device corners.
        let (x0, y0) = ctm.apply(left, bottom)?;
        let (x1, y1) = ctm.apply(right, top)?;
        let device_bounds = [
            (x0.min(x1).max(Fixed::ZERO), y0.min(y1).max(Fixed::ZERO)),
            (
                x0.max(x1).min(Fixed::from_int(width as i64)?),
                y0.max(y1).min(Fixed::from_int(height as i64)?),
            ),
        ];
        let pdf_sha256 = doc
            .sha256()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            pdf_sha256,
            page: page.index.checked_add(1).ok_or_else(Error::overflow)?,
            width,
            height,
            bounds,
            user_unit: page.user_unit,
            dpi,
            rotate: page.rotate,
            ctm,
            device_bounds,
        })
    }

    /// The initial PDF-to-image matrix [a, b, c, d, e, f], as signed decimal
    /// strings of raw Q32.32 integers.
    pub fn matrix(&self) -> [String; 6] {
        let Matrix { a, b, c, d, e, f } = self.ctm;
        [a, b, c, d, e, f].map(|coefficient| coefficient.raw().to_string())
    }

    pub(crate) fn pdf_to_pixel(&self, x: Fixed, y: Fixed) -> Result<(Fixed, Fixed)> {
        self.ctm.apply(x, y)
    }

    /// Maps a point from image space, with its origin at the top-left outer
    /// edge, to PDF default user space. Pixel centers are half-integers.
    /// Points beyond the transformed rectangle, including the padding
    /// introduced by rounding up pixel dimensions, have no inverse here.
    pub fn pixel_to_pdf(&self, x: Fixed, y: Fixed) -> Result<Option<(Fixed, Fixed)>> {
        let [(x0, y0), (x1, y1)] = self.device_bounds;
        if !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y) {
            return Ok(None);
        }
        let Matrix { a, b, c, d, e, f } = self.ctm;
        // For a quarter turn, cancelling the common factor in the determinant
        // and each numerator gives one quotient per axis. Keep the translated
        // point wide and round only the final quotients.
        let invert = |coordinate: Fixed, offset: Fixed, scale: Fixed| {
            let delta = i128::from(coordinate.raw()) - i128::from(offset.raw());
            Fixed::from_wide(div_round(delta << 32, i128::from(scale.raw())))
        };
        let point = if b == Fixed::ZERO {
            (invert(x, e, a)?, invert(y, f, d)?)
        } else {
            (invert(y, f, b)?, invert(x, e, c)?)
        };
        Ok(Some(point))
    }
}
