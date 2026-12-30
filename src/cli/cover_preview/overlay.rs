use std::ops::Range;

use crate::color::{srgb_decode, srgb_encode};
use crate::error::Result;
use crate::fixed::Fixed;
use crate::raster::Canvas;
use crate::render::PageGeometry;

use super::finishing::{Finish, Finishing};

const FOLD: [u8; 3] = [0, 85, 200];
pub(super) const TRIM: [u8; 3] = [215, 0, 85];

/// The horizontal and the vertical range of the trim box in pixels.
fn trim_pixels(
    geometry: &PageGeometry,
    finishing: &Finishing,
) -> Result<((Fixed, Fixed), (Fixed, Fixed))> {
    let [left, bottom, right, top] = finishing.trim_box;
    let (x0, y0) = geometry.pdf_to_pixel(left, bottom)?;
    let (x1, y1) = geometry.pdf_to_pixel(right, top)?;
    Ok(((x0.min(x1), x0.max(x1)), (y0.min(y1), y0.max(y1))))
}

/// Applies the look of the PP within the trim box.
pub(super) fn pp(
    canvas: &mut Canvas,
    geometry: &PageGeometry,
    finishing: &Finishing,
) -> Result<()> {
    if matches!(finishing.finish, Finish::None) {
        return Ok(());
    }
    let ((left_px, right_px), (top_px, bottom_px)) = trim_pixels(geometry, finishing)?;
    let width = canvas.width;
    let lut = pp_transfer(finishing.finish)?;
    let columns = center_range(left_px, right_px, width)?;
    for y in center_range(top_px, bottom_px, canvas.height)? {
        for channel in
            &mut canvas.pixels[(y * width + columns.start) * 3..(y * width + columns.end) * 3]
        {
            *channel = lut[usize::from(*channel)];
        }
    }
    Ok(())
}

/// Draws the folds between the panels, and the trim box if `trim`.
pub(super) fn guides(
    canvas: &mut Canvas,
    geometry: &PageGeometry,
    finishing: &Finishing,
    trim: bool,
) -> Result<()> {
    let ((left_px, right_px), (top_px, bottom_px)) = trim_pixels(geometry, finishing)?;
    // Coverage includes a fractional outer pixel, unlike the PP mask
    // which samples just pixel centers. Place the trim stroke inward.
    let columns = coverage(left_px, right_px, canvas.width);
    let rows = coverage(top_px, bottom_px, canvas.height);
    for panel in &finishing.panels[1..] {
        let (x, y) = geometry.pdf_to_pixel(panel.bounds[0], finishing.trim_box[1])?;
        if matches!(geometry.rotate, 90 | 270) {
            if let Ok(row) = usize::try_from(y.floor())
                && rows.contains(&row)
            {
                horizontal(canvas, row, columns.clone(), FOLD);
            }
        } else if let Ok(column) = usize::try_from(x.floor())
            && columns.contains(&column)
        {
            vertical(canvas, column, rows.clone(), FOLD);
        }
    }
    if trim && !rows.is_empty() && !columns.is_empty() {
        horizontal(canvas, rows.start, columns.clone(), TRIM);
        if rows.len() > 1 {
            horizontal(canvas, rows.end - 1, columns.clone(), TRIM);
        }
        let inner = (rows.start + 1)..rows.end.saturating_sub(1);
        vertical(canvas, columns.start, inner.clone(), TRIM);
        if columns.len() > 1 {
            vertical(canvas, columns.end - 1, inner, TRIM);
        }
    }
    Ok(())
}

fn coverage(start: Fixed, end: Fixed, limit: usize) -> Range<usize> {
    bounded(start.floor(), limit)..bounded(end.ceil(), limit)
}

fn center_range(start: Fixed, end: Fixed, limit: usize) -> Result<Range<usize>> {
    let half = Fixed::from_raw(1 << 31);
    Ok(bounded(start.checked_sub(half)?.ceil(), limit)
        ..bounded(end.checked_sub(half)?.ceil(), limit))
}

fn bounded(value: i64, limit: usize) -> usize {
    value.clamp(0, limit as i64) as usize
}

fn horizontal(canvas: &mut Canvas, y: usize, columns: Range<usize>, rgb: [u8; 3]) {
    let start = (y * canvas.width + columns.start) * 3;
    let end = (y * canvas.width + columns.end) * 3;
    canvas.pixels[start..end].as_chunks_mut::<3>().0.fill(rgb);
}

fn vertical(canvas: &mut Canvas, x: usize, rows: Range<usize>, rgb: [u8; 3]) {
    for y in rows {
        let start = (y * canvas.width + x) * 3;
        canvas.pixels[start..start + 3].copy_from_slice(&rgb);
    }
}

fn pp_transfer(finish: Finish) -> Result<[u8; 256]> {
    let (strength, exponent) = match finish {
        Finish::None => return Ok(std::array::from_fn(|index| index as u8)),
        Finish::Gloss => (Fixed::parse(b"0.35")?, 32),
        Finish::Matte => (Fixed::parse(b"0.04")?, 8),
    };
    // N=L=(0,0,1) and V=(3/5,0,4/5). With H=(L+V)/|L+V|,
    // N·H = sqrt((1 + V_z)/2) = sqrt(9/10).
    let half_z = Fixed::parse(b"0.9")?.sqrt()?;
    let power = (0..exponent).try_fold(Fixed::ONE, |value, _| value.checked_mul(half_z))?;
    let reflection = strength.checked_mul(power)?;
    let full = Fixed::from_int(255)?;
    let mut output = [0; 256];
    for (code, result) in output.iter_mut().enumerate() {
        let base = srgb_decode(Fixed::from_int(code as i64)?.checked_div(full)?)?;
        let light = Fixed::ONE.checked_sub(base)?.checked_mul(reflection)?;
        *result = srgb_encode(base.checked_add(light)?)?
            .checked_mul(full)?
            .round()
            .clamp(0, 255) as u8;
    }
    Ok(output)
}
