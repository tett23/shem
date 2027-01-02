//! Patterns: the Pattern color space, tiling patterns and shading
//! patterns (ISO 32000-2 8.7, docs/adr/0072).
//!
//! A pattern paints the pixels of a fill, a stroke or a glyph through the
//! coverage of the shape: a shading pattern with its shading or its
//! `Background`, a tiling pattern with the image of its cell, drawn once
//! and moved by whole pixels to each cell.

use super::shading::{Inverse, Shading};
use super::{Paint, Renderer};
use crate::clip::{Clip, mul_alpha};
use crate::content::{self, Components};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, round_shift};
use crate::function;
use crate::pdf::{Dict, Document, Object};
use crate::raster::{Canvas, FillRule, Path, visit_rows};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::OnceLock;

/// The most pixels of the image of a tiling pattern's cell.
pub(super) const MAX_CELL_PIXELS: usize = 1 << 24;
/// The most cells of a tiling pattern laid in one fill.
pub(super) const MAX_CELLS: usize = 1 << 20;
/// The most levels of patterns within patterns.
const MAX_DEPTH: usize = 8;
/// The side of a window of the image of a cell drawn on demand.
const WINDOW: usize = 256;
/// The most windows kept at once.
const MAX_WINDOWS: usize = 16;

#[cfg(test)]
thread_local! {
    /// The limits on the image of a cell and on the cells laid, which the
    /// tests lower.
    pub(super) static LIMITS: std::cell::Cell<(usize, usize)> =
        const { std::cell::Cell::new((MAX_CELL_PIXELS, MAX_CELLS)) };
}

/// The limits on the pixels of the image of a cell and on the cells laid.
fn limits() -> (usize, usize) {
    #[cfg(test)]
    {
        LIMITS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        (MAX_CELL_PIXELS, MAX_CELLS)
    }
}

/// A pattern of the resources.
pub(super) enum Pattern {
    Tiling(Tiling),
    Shading {
        shading: Shading,
        matrix: Matrix,
        state: Option<Dict>,
    },
}

/// A tiling pattern (ISO 32000-2 8.7.3).
pub(super) struct Tiling {
    /// `PaintType 1`; `2` is uncolored.
    colored: bool,
    bbox: [Fixed; 4],
    steps: (Fixed, Fixed),
    matrix: Matrix,
    resources: Dict,
    content: Vec<u8>,
}

fn malformed(what: &str) -> Error {
    Error::new(format!("invalid pattern {what}"))
}

fn numbers(doc: &Document, dict: &Dict, key: &str) -> Result<Option<Vec<Fixed>>> {
    match doc.get(dict, key)? {
        None => Ok(None),
        Some(Object::Array(values)) => values
            .iter()
            .map(|v| doc.number(v))
            .collect::<Result<Vec<_>>>()
            .map(Some),
        Some(_) => Err(malformed(key)),
    }
}

fn matrix(doc: &Document, dict: &Dict) -> Result<Matrix> {
    match numbers(doc, dict, "Matrix")? {
        None => Ok(Matrix::IDENTITY),
        Some(v) => Ok(Matrix::new(v.try_into().map_err(|_| malformed("Matrix"))?)),
    }
}

impl Pattern {
    pub(super) fn load(
        doc: &Document,
        object: &Object,
        cache: &mut function::Cache,
    ) -> Result<Pattern> {
        let resolved = doc.resolve(object)?;
        let (dict, stream) = match &resolved {
            Object::Dict(dict) => (dict, None),
            Object::Stream(stream) => (&stream.dict, Some(stream)),
            _ => return Err(Error::new("a pattern is not a dictionary")),
        };
        let kind = doc
            .get(dict, "PatternType")?
            .ok_or_else(|| Error::new("a pattern without PatternType"))?;
        match kind.as_int() {
            Some(1) => {
                let stream =
                    stream.ok_or_else(|| Error::new("a tiling pattern is not a stream"))?;
                let int = |key: &str, valid: &[i64]| -> Result<i64> {
                    doc.get(dict, key)?
                        .and_then(|v| v.as_int())
                        .filter(|n| valid.contains(n))
                        .ok_or_else(|| malformed(key))
                };
                let colored = int("PaintType", &[1, 2])? == 1;
                int("TilingType", &[1, 2, 3])?;
                let bbox =
                    doc.rectangle(&doc.get(dict, "BBox")?.ok_or_else(|| malformed("BBox"))?)?;
                let step = |key: &str| -> Result<Fixed> {
                    let v = doc.number(&doc.get(dict, key)?.ok_or_else(|| malformed(key))?)?;
                    if v == Fixed::ZERO {
                        return Err(malformed(key));
                    }
                    Ok(v)
                };
                let steps = (step("XStep")?, step("YStep")?);
                let resources = doc.get_dict(dict, "Resources")?.unwrap_or_default();
                Ok(Pattern::Tiling(Tiling {
                    colored,
                    bbox,
                    steps,
                    matrix: matrix(doc, dict)?,
                    resources,
                    content: doc.stream_data(stream)?,
                }))
            }
            Some(2) => {
                let shading = doc
                    .get(dict, "Shading")?
                    .ok_or_else(|| Error::new("a shading pattern without Shading"))?;
                let state = match doc.get(dict, "ExtGState")? {
                    None => None,
                    Some(Object::Dict(state)) => Some(state),
                    Some(other) => {
                        return Err(Error::new(format!(
                            "the ExtGState of a pattern is not a dictionary: {}",
                            other.describe()
                        )));
                    }
                };
                Ok(Pattern::Shading {
                    shading: Shading::load(doc, &shading, cache)?,
                    matrix: matrix(doc, dict)?,
                    state,
                })
            }
            _ => Err(Error::new(format!(
                "unsupported PatternType {}",
                kind.describe()
            ))),
        }
    }

    fn matrix(&self) -> Matrix {
        match self {
            Pattern::Tiling(t) => t.matrix,
            Pattern::Shading { matrix, .. } => *matrix,
        }
    }

    fn uncolored(&self) -> bool {
        matches!(self, Pattern::Tiling(t) if !t.colored)
    }
}

/// The paint of a pattern selected by `scn` or `SCN`: the pattern, the
/// map of its space to the device, and the color of an uncolored pattern.
pub(super) struct Fill {
    pattern: Arc<Pattern>,
    device: Matrix,
    color: [u8; 3],
    /// The image of the cell of a tiling pattern, drawn at the first fill;
    /// in the check, that its content was read.
    cell: OnceLock<Option<Arc<CellImage>>>,
}

impl std::fmt::Debug for Fill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fill")
            .field("device", &self.device)
            .finish()
    }
}

/// The image of a cell in device space: its origin, its size, and for
/// each pixel and channel the color over black and its opacity.
struct CellImage {
    origin: (i64, i64),
    width: usize,
    height: usize,
    pixels: Vec<[u8; 6]>,
}

/// The pixels of a cell's image as a fill reads them: an image drawn
/// once, or windows of it drawn on demand.
enum Source {
    Image(Arc<CellImage>),
    Windows(BTreeMap<(i64, i64), CellImage>),
}

/// Where the cells of a tiling pattern fall on the device.
struct Lattice {
    /// The pixels of the image of the first cell, relative to the pixel
    /// of its origin.
    image: (i64, i64, i64, i64),
    /// The offsets of one step along each axis, in units of 2^-64 pixel.
    steps: [(i128, i128); 2],
    /// The map of offsets to the multiples of the steps.
    inverse: Inverse,
    step_raw: (i64, i64),
}

impl Lattice {
    fn new(tiling: &Tiling, device: &Matrix) -> Result<Option<Lattice>> {
        let [x0, y0, x1, y1] = tiling.bbox;
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
            .map(|(x, y)| device.apply(x, y))
            .into_iter()
            .collect::<Result<Vec<_>>>()?;
        let lo_x = corners.iter().map(|p| p.0).min().unwrap().floor();
        let hi_x = corners.iter().map(|p| p.0).max().unwrap().ceil();
        let lo_y = corners.iter().map(|p| p.1).min().unwrap().floor();
        let hi_y = corners.iter().map(|p| p.1).max().unwrap().ceil();
        let wide = |a: Fixed, b: Fixed| i128::from(a.raw()) * i128::from(b.raw());
        let (xs, ys) = tiling.steps;
        let linear = Matrix::new([
            device.a,
            device.b,
            device.c,
            device.d,
            Fixed::ZERO,
            Fixed::ZERO,
        ]);
        let Some(inverse) = Inverse::new(linear)? else {
            return Ok(None);
        };
        Ok(Some(Lattice {
            image: (lo_x, lo_y, hi_x.max(lo_x + 1), hi_y.max(lo_y + 1)),
            steps: [
                (wide(xs, device.a), wide(xs, device.b)),
                (wide(ys, device.c), wide(ys, device.d)),
            ],
            inverse,
            step_raw: (xs.raw(), ys.raw()),
        }))
    }

    fn size(&self) -> (usize, usize) {
        let (x0, y0, x1, y1) = self.image;
        ((x1 - x0) as usize, (y1 - y0) as usize)
    }

    /// The offset of cell `(k, l)` from the first, rounded to the nearest
    /// pixel with ties to even.
    fn offset(&self, k: i64, l: i64) -> Option<(i64, i64)> {
        let [(ux, uy), (vx, vy)] = self.steps;
        let at = |u: i128, v: i128| {
            i128::from(k)
                .checked_mul(u)?
                .checked_add(i128::from(l).checked_mul(v)?)
                .map(|s| round_shift(s, 64))
                .and_then(|s| i64::try_from(s).ok())
        };
        Some((at(ux, vx)?, at(uy, vy)?))
    }

    /// The cells whose offsets may fall in the device box `[x0, x1] ×
    /// [y0, y1]` of whole pixels: the ranges of `k` and `l`.
    fn cells(&self, (x0, y0, x1, y1): (i64, i64, i64, i64)) -> Result<((i64, i64), (i64, i64))> {
        let mut ks = (i64::MAX, i64::MIN);
        let mut ls = (i64::MAX, i64::MIN);
        for (x, y) in [
            (x0 - 1, y0 - 1),
            (x1 + 1, y0 - 1),
            (x0 - 1, y1 + 1),
            (x1 + 1, y1 + 1),
        ] {
            let (px, py) = self
                .inverse
                .point(i128::from(x) << 32, i128::from(y) << 32)?;
            let k = i128::from(px) / i128::from(self.step_raw.0);
            let l = i128::from(py) / i128::from(self.step_raw.1);
            let k = i64::try_from(k).map_err(|_| Error::overflow())?;
            let l = i64::try_from(l).map_err(|_| Error::overflow())?;
            ks = (ks.0.min(k), ks.1.max(k));
            ls = (ls.0.min(l), ls.1.max(l));
        }
        Ok(((ks.0 - 1, ks.1 + 1), (ls.0 - 1, ls.1 + 1)))
    }
}

/// The coverage of a fill within the clip over a box of the canvas.
struct Mask {
    x0: usize,
    y0: usize,
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl Mask {
    fn get(&self, x: usize, y: usize) -> u8 {
        self.alpha[(y - self.y0) * self.width + (x - self.x0)]
    }
}

/// Composites a pixel of a cell (its color over black and its opacity, for
/// each channel) over a pixel of the canvas with coverage `a`:
/// `(p a 255 + t (255² − α a)) / 255²`, rounded.
fn composite(target: &mut [u8], cell: &[u8; 6], a: u8) {
    let a = u32::from(a);
    for c in 0..3 {
        let (p, alpha, t) = (
            u32::from(cell[c]),
            u32::from(cell[3 + c]),
            u32::from(target[c]),
        );
        let n = p * a * 255 + t * (65025 - alpha * a);
        target[c] = ((n + 32512) / 65025) as u8;
    }
}

impl Renderer<'_> {
    /// The paint of `scn` or `SCN` (`op`) with a pattern name, in a Pattern
    /// color space whose base is `base` (docs/adr/0072).
    pub(super) fn pattern_paint(
        &mut self,
        op: &str,
        base: Option<&crate::color::ColorSpace>,
        name: &[u8],
        components: Option<&Components>,
    ) -> Result<Option<Paint>> {
        let patterns = self
            .doc
            .get_dict(&self.resources, "Pattern")?
            .unwrap_or_default();
        let object = patterns.get(name).ok_or_else(|| {
            Error::new(format!(
                "no pattern {} in the resources",
                String::from_utf8_lossy(name)
            ))
        })?;
        let pattern = Pattern::load(self.doc, object, &mut self.functions)?;
        let color = if pattern.uncolored() {
            let base = base.ok_or_else(|| {
                Error::new(format!(
                    "{op} with an uncolored pattern in a Pattern space without a base"
                ))
            })?;
            let values = components.ok_or_else(|| {
                Error::new(format!("{op} with an uncolored pattern without a color"))
            })?;
            match base.scn(op, values.as_slice(), self.state.rendering)? {
                Some(rgb) => rgb,
                None => return Ok(None),
            }
        } else {
            [0, 0, 0]
        };
        let device = pattern.matrix().concat(&self.pattern_base)?;
        Ok(Some(Paint::Pattern(Arc::new(Fill {
            pattern: Arc::new(pattern),
            device,
            color,
            cell: OnceLock::new(),
        }))))
    }

    /// Fills a path under a rule with a pattern, within the clip.
    pub(super) fn fill_pattern(&mut self, path: &Path, rule: FillRule, fill: &Fill) -> Result<()> {
        if self.hidden_from.is_some() {
            return Ok(());
        }
        match &*fill.pattern {
            Pattern::Shading { shading, state, .. } => {
                self.fill_shading(path, rule, fill, shading, state.as_ref())
            }
            Pattern::Tiling(tiling) => self.fill_tiling(path, rule, fill, tiling),
        }
    }

    /// The coverage of a path under a rule within the clip.
    fn mask(&mut self, path: &Path, rule: FillRule) -> Option<Mask> {
        let clip = self.state.clip.map(|i| self.clips.get(i));
        let (cx0, cy0, cx1, cy1) = match clip {
            Some(clip) => clip.bounds()?,
            None => (0, 0, self.width, self.height),
        };
        let one = i64::from(crate::raster::ONE);
        let points = path.points();
        let lo_x = points.iter().map(|p| i64::from(p.0)).min()?.div_euclid(one);
        let hi_x = points.iter().map(|p| i64::from(p.0)).max()?.div_euclid(one) + 1;
        let lo_y = points.iter().map(|p| i64::from(p.1)).min()?.div_euclid(one);
        let hi_y = points.iter().map(|p| i64::from(p.1)).max()?.div_euclid(one) + 1;
        let fit = |v: i64, lo: usize, hi: usize| v.clamp(lo as i64, hi as i64) as usize;
        let (x0, x1) = (fit(lo_x, cx0, cx1), fit(hi_x, cx0, cx1));
        let (y0, y1) = (fit(lo_y, cy0, cy1), fit(hi_y, cy0, cy1));
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (width, height) = (x1 - x0, y1 - y0);
        let mut alpha = vec![0; width * height];
        visit_rows(
            path,
            rule,
            self.width,
            self.height,
            &mut self.scratch,
            |y, run_x, alphas| {
                if y < y0 || y >= y1 {
                    return;
                }
                for (x, &a) in (run_x..).zip(alphas) {
                    if x >= x0 && x < x1 {
                        let c = clip.map_or(255, |clip: &Clip| clip.value(x, y));
                        alpha[(y - y0) * width + (x - x0)] = mul_alpha(a, c);
                    }
                }
            },
        );
        Some(Mask {
            x0,
            y0,
            width,
            height,
            alpha,
        })
    }

    /// Fills with a shading pattern: the shading placed by the pattern's
    /// matrix, within its `BBox` in pattern space, and `Background`
    /// elsewhere, after the `ExtGState` of the pattern (docs/adr/0072).
    fn fill_shading(
        &mut self,
        path: &Path,
        rule: FillRule,
        fill: &Fill,
        shading: &Shading,
        state: Option<&Dict>,
    ) -> Result<()> {
        self.save()?;
        let depth = self.stack.len();
        let result = (|| {
            if let Some(state) = state {
                self.apply_ext_gstate(state)?;
            }
            if let Some(bbox) = shading.bbox {
                self.state.ctm = fill.device;
                self.clip_rectangle(bbox)?;
            }
            let rendering = self.state.rendering;
            let background = shading.background(rendering)?;
            let mask = if self.paint {
                self.mask(path, rule)
            } else {
                None
            };
            let bounds = mask.as_ref().map_or((0, 0, 0, 0), |m| {
                (m.x0, m.y0, m.x0 + m.width, m.y0 + m.height)
            });
            let mut painted = vec![false; mask.as_ref().map_or(0, |m| m.alpha.len())];
            let (canvas, capture) = (&mut self.canvas, &mut self.capture);
            shading.paint(
                fill.device,
                (self.width, self.height),
                bounds,
                rendering,
                &|x, y| mask.as_ref().is_some_and(|mask| mask.get(x, y) > 0),
                &mut |x, y, rgb| {
                    let Some(mask) = &mask else { return };
                    let a = mask.get(x, y);
                    painted[(y - mask.y0) * mask.width + (x - mask.x0)] = true;
                    if a > 0 {
                        crate::raster::paint_on(canvas, capture.as_mut(), x, y, a, rgb);
                    }
                },
            )?;
            if let (Some(mask), Some(rgb)) = (&mask, background) {
                for (i, (&a, &done)) in mask.alpha.iter().zip(&painted).enumerate() {
                    if a > 0 && !done {
                        let (x, y) = (mask.x0 + i % mask.width, mask.y0 + i / mask.width);
                        crate::raster::paint_on(
                            &mut self.canvas,
                            self.capture.as_mut(),
                            x,
                            y,
                            a,
                            rgb,
                        );
                    }
                }
            }
            Ok(())
        })();
        self.stack.truncate(depth);
        let saved = self.stack.pop().expect("the state saved for the pattern");
        self.state = saved.graphics;
        self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
        result
    }

    /// Fills with a tiling pattern: the image of the cell, drawn once, at
    /// the offsets of the cells rounded to whole pixels; or, beyond the
    /// limits, pixel by pixel (docs/adr/0072).
    fn fill_tiling(
        &mut self,
        path: &Path,
        rule: FillRule,
        fill: &Fill,
        tiling: &Tiling,
    ) -> Result<()> {
        let Some(lattice) = Lattice::new(tiling, &fill.device)? else {
            return Ok(());
        };
        let (width, height) = lattice.size();
        let (max_pixels, max_cells) = limits();
        let small = width
            .checked_mul(height)
            .is_some_and(|pixels| pixels <= max_pixels);
        if !self.paint {
            // The check reads the content of the cell once.
            if fill.cell.get().is_none() {
                self.run_cell(tiling, fill.device, None)?;
                let _ = fill.cell.set(None);
            }
            return Ok(());
        }
        let Some(mask) = self.mask(path, rule) else {
            return Ok(());
        };
        let image = if small {
            match fill.cell.get() {
                Some(Some(image)) => Some(image.clone()),
                _ => {
                    let (x0, y0, _, _) = lattice.image;
                    let image =
                        Arc::new(self.cell_image(tiling, fill, (x0, y0, width, height), true)?);
                    let _ = fill.cell.set(Some(image.clone()));
                    Some(image)
                }
            }
        } else {
            None
        };
        let (ix0, iy0, ix1, iy1) = lattice.image;
        let region = (
            mask.x0 as i64,
            mask.y0 as i64,
            (mask.x0 + mask.width) as i64,
            (mask.y0 + mask.height) as i64,
        );
        let ((k0, k1), (l0, l1)) = lattice.cells((
            region.0 - ix1,
            region.1 - iy1,
            region.2 - ix0,
            region.3 - iy0,
        ))?;
        let count =
            u128::from((k1 - k0 + 1).unsigned_abs()) * u128::from((l1 - l0 + 1).unsigned_abs());
        let mut source = match image {
            Some(image) => Source::Image(image),
            None => Source::Windows(BTreeMap::new()),
        };
        if count <= max_cells as u128
            && let Source::Image(image) = &source
        {
            for l in l0..=l1 {
                for k in k0..=k1 {
                    crate::stop::check()?;
                    let Some((ox, oy)) = lattice.offset(k, l) else {
                        continue;
                    };
                    self.lay(&mask, image, (ox, oy));
                }
            }
            return Ok(());
        }
        // Pixel by pixel: the cells whose images hold each pixel, in the
        // order in which they are laid.
        for y in mask.y0..mask.y0 + mask.height {
            crate::stop::check()?;
            for x in mask.x0..mask.x0 + mask.width {
                let a = mask.get(x, y);
                if a == 0 {
                    continue;
                }
                let (px, py) = (x as i64, y as i64);
                let ((k0, k1), (l0, l1)) =
                    lattice.cells((px - ix1, py - iy1, px - ix0, py - iy0))?;
                for l in l0..=l1 {
                    for k in k0..=k1 {
                        let Some((ox, oy)) = lattice.offset(k, l) else {
                            continue;
                        };
                        let (cx, cy) = (px - ox, py - oy);
                        if cx < ix0 || cx >= ix1 || cy < iy0 || cy >= iy1 {
                            continue;
                        }
                        let cell =
                            self.cell_pixel(&mut source, tiling, fill, &lattice, (cx, cy))?;
                        self.lay_pixel(x, y, &cell, a);
                    }
                }
            }
        }
        Ok(())
    }

    /// Lays the image of a cell at an offset on the pixels of the mask.
    fn lay(&mut self, mask: &Mask, image: &CellImage, (ox, oy): (i64, i64)) {
        let (x0, y0) = (image.origin.0 + ox, image.origin.1 + oy);
        let (x1, y1) = (x0 + image.width as i64, y0 + image.height as i64);
        let lo_x = x0.max(mask.x0 as i64);
        let hi_x = x1.min((mask.x0 + mask.width) as i64);
        let lo_y = y0.max(mask.y0 as i64);
        let hi_y = y1.min((mask.y0 + mask.height) as i64);
        for y in lo_y..hi_y {
            for x in lo_x..hi_x {
                let a = mask.get(x as usize, y as usize);
                if a == 0 {
                    continue;
                }
                let cell = &image.pixels[(y - y0) as usize * image.width + (x - x0) as usize];
                self.lay_pixel(x as usize, y as usize, cell, a);
            }
        }
    }

    /// Composites a pixel of a cell over the canvas with coverage `a`, or
    /// paints it on the capture of the object as a color and an opacity:
    /// the largest opacity of its channels, and the color over black
    /// divided by it (docs/adr/0073).
    fn lay_pixel(&mut self, x: usize, y: usize, cell: &[u8; 6], a: u8) {
        match &mut self.capture {
            None => {
                let i = (y * self.width + x) * 3;
                composite(&mut self.canvas.pixels[i..i + 3], cell, a);
            }
            Some(capture) => {
                let alpha = cell[3].max(cell[4]).max(cell[5]);
                if alpha == 0 {
                    return;
                }
                let rgb = [0, 1, 2].map(|k| {
                    let c = u32::from(cell[k]) * 255;
                    ((c + u32::from(alpha) / 2) / u32::from(alpha)).min(255) as u8
                });
                capture.paint_pixel(&mut self.canvas, x, y, mul_alpha(a, alpha), rgb);
            }
        }
    }

    /// The pixel of the image of the first cell at device pixel `(x, y)`.
    fn cell_pixel(
        &mut self,
        source: &mut Source,
        tiling: &Tiling,
        fill: &Fill,
        lattice: &Lattice,
        (x, y): (i64, i64),
    ) -> Result<[u8; 6]> {
        match source {
            Source::Image(image) => {
                let (dx, dy) = ((x - image.origin.0) as usize, (y - image.origin.1) as usize);
                Ok(image.pixels[dy * image.width + dx])
            }
            Source::Windows(windows) => {
                let (ix0, iy0, ix1, iy1) = lattice.image;
                let side = window_side();
                let key = ((x - ix0).div_euclid(side), (y - iy0).div_euclid(side));
                if !windows.contains_key(&key) {
                    if windows.len() >= MAX_WINDOWS {
                        windows.clear();
                    }
                    let (wx, wy) = (ix0 + key.0 * side, iy0 + key.1 * side);
                    let size = ((ix1 - wx).min(side) as usize, (iy1 - wy).min(side) as usize);
                    let image = self.cell_image(tiling, fill, (wx, wy, size.0, size.1), false)?;
                    windows.insert(key, image);
                }
                let image = &windows[&key];
                let (dx, dy) = ((x - image.origin.0) as usize, (y - image.origin.1) as usize);
                Ok(image.pixels[dy * image.width + dx])
            }
        }
    }

    /// Draws the pixels `(x0, y0)` to `(x0 + width, y0 + height)` of the
    /// first cell: over white and over black for a colored pattern, or in
    /// black over white for an uncolored one, whose color is the base
    /// color. The content of the cell is counted in the limits of the page
    /// once (`first`).
    fn cell_image(
        &mut self,
        tiling: &Tiling,
        fill: &Fill,
        (x0, y0, width, height): (i64, i64, usize, usize),
        first: bool,
    ) -> Result<CellImage> {
        let counters = (self.forms, self.form_bytes);
        let shift = Matrix::translation(Fixed::from_int(-x0)?, Fixed::from_int(-y0)?);
        let ctm = fill.device.concat(&shift)?;
        let over = |renderer: &mut Self, background: u8| -> Result<Canvas> {
            let mut canvas = Canvas::new(width, height);
            canvas.pixels.fill(background);
            Ok(renderer
                .run_cell(tiling, ctm, Some(canvas))?
                .expect("a canvas"))
        };
        let white = over(self, 255)?;
        let counted = (self.forms, self.form_bytes);
        let pixels = if tiling.colored {
            let black = over(self, 0)?;
            (self.forms, self.form_bytes) = counted;
            white
                .pixels
                .as_chunks::<3>()
                .0
                .iter()
                .zip(black.pixels.as_chunks::<3>().0)
                .map(|(w, b)| {
                    [
                        b[0],
                        b[1],
                        b[2],
                        255 - (w[0] - b[0]),
                        255 - (w[1] - b[1]),
                        255 - (w[2] - b[2]),
                    ]
                })
                .collect()
        } else {
            white
                .pixels
                .as_chunks::<3>()
                .0
                .iter()
                .map(|w| {
                    let alpha = 255 - w[0];
                    let premultiplied = fill
                        .color
                        .map(|c| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8);
                    [
                        premultiplied[0],
                        premultiplied[1],
                        premultiplied[2],
                        alpha,
                        alpha,
                        alpha,
                    ]
                })
                .collect()
        };
        if !first {
            (self.forms, self.form_bytes) = counters;
        }
        Ok(CellImage {
            origin: (x0, y0),
            width,
            height,
            pixels,
        })
    }

    /// Runs the content of a cell under `ctm` on a canvas, or without
    /// painting; with a fresh graphics state and its own clips, within the
    /// `BBox` of the cell (ISO 32000-2 8.7.3.1).
    fn run_cell(
        &mut self,
        tiling: &Tiling,
        ctm: Matrix,
        canvas: Option<Canvas>,
    ) -> Result<Option<Canvas>> {
        if self.pattern_depth >= MAX_DEPTH {
            return Err(Error::new("patterns nested too deeply"));
        }
        let mut ops = Vec::new();
        let spaces = content::space_components(self.doc, Some(&tiling.resources));
        content::parse_into_with_spaces(&tiling.content, &mut ops, self.doc.version(), &spaces)?;
        content::check_resources(self.doc, &tiling.resources, &ops)?;
        let paint = canvas.is_some();
        let (width, height) = canvas
            .as_ref()
            .map_or((self.width, self.height), |c| (c.width, c.height));
        let mut state = super::GraphicsState::initial(ctm)?;
        if !tiling.colored {
            state.fill = Some(Paint::Rgb([0, 0, 0]));
            state.stroke = Some(Paint::Rgb([0, 0, 0]));
        }
        let saved = Isolated {
            canvas: std::mem::replace(&mut self.canvas, canvas.unwrap_or_default()),
            capture: self.capture.take(),
            transparency: std::mem::take(&mut self.transparency),
            width: std::mem::replace(&mut self.width, width),
            height: std::mem::replace(&mut self.height, height),
            frame: std::mem::replace(
                &mut self.frame,
                crate::raster::Frame::around(width, height, 0),
            ),
            paint: std::mem::replace(&mut self.paint, paint),
            state: std::mem::replace(&mut self.state, state),
            stack: std::mem::take(&mut self.stack),
            path: std::mem::take(&mut self.path),
            user_path: std::mem::take(&mut self.user_path),
            text: self.text.take(),
            text_clip: std::mem::take(&mut self.text_clip),
            clips: std::mem::take(&mut self.clips),
            pending_clip: self.pending_clip.take(),
            resources: std::mem::replace(
                &mut self.resources,
                std::borrow::Cow::Owned(tiling.resources.clone()),
            ),
            fonts: std::mem::take(&mut self.fonts),
            pattern_base: std::mem::replace(&mut self.pattern_base, ctm),
            marking: std::mem::take(&mut self.marking),
            marked_depth: std::mem::replace(&mut self.marked_depth, 0),
            hidden_from: self.hidden_from.take(),
            form_bounds: self.form_bounds.take(),
            uncolored: std::mem::replace(&mut self.uncolored, !tiling.colored),
        };
        self.pattern_depth += 1;
        let result = (|| {
            self.clip_rectangle(tiling.bbox)?;
            self.run_ops(&ops)
        })();
        self.pattern_depth -= 1;
        self.flush_pending();
        let canvas = std::mem::replace(&mut self.canvas, saved.canvas);
        self.capture = saved.capture;
        self.transparency = saved.transparency;
        self.width = saved.width;
        self.height = saved.height;
        self.frame = saved.frame;
        self.paint = saved.paint;
        self.state = saved.state;
        self.stack = saved.stack;
        self.path = saved.path;
        self.user_path = saved.user_path;
        self.text = saved.text;
        self.text_clip = saved.text_clip;
        self.clips = saved.clips;
        self.pending_clip = saved.pending_clip;
        self.resources = saved.resources;
        self.fonts = saved.fonts;
        self.pattern_base = saved.pattern_base;
        self.marking = saved.marking;
        self.marked_depth = saved.marked_depth;
        self.hidden_from = saved.hidden_from;
        self.form_bounds = saved.form_bounds;
        self.uncolored = saved.uncolored;
        result.map(|()| paint.then_some(canvas))
    }
}

/// The parts of the renderer that the content of a cell replaces.
struct Isolated<'a> {
    canvas: Canvas,
    capture: Option<crate::raster::Capture>,
    transparency: super::group::Context,
    width: usize,
    height: usize,
    frame: crate::raster::Frame,
    paint: bool,
    state: super::GraphicsState,
    stack: Vec<super::SavedState>,
    path: Path,
    user_path: crate::raster::PathOf<i64>,
    text: Option<super::TextMatrices>,
    text_clip: Path,
    clips: crate::clip::ClipStack,
    pending_clip: Option<FillRule>,
    resources: std::borrow::Cow<'a, Dict>,
    fonts: BTreeMap<Vec<u8>, Arc<crate::font::Font>>,
    pattern_base: Matrix,
    marking: super::fallback::Marking,
    marked_depth: usize,
    hidden_from: Option<usize>,
    form_bounds: Option<([crate::raster::Point; 4], Option<u32>)>,
    uncolored: bool,
}

/// The side of a window of a cell's image: at most [`WINDOW`], and
/// within the limit on the pixels of an image.
fn window_side() -> i64 {
    let (pixels, _) = limits();
    (WINDOW as i64).min((pixels as u128).isqrt().max(1) as i64)
}
