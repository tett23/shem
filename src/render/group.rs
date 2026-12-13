//! Transparency (docs/adr/0073): the compositing of the objects painted
//! with a constant opacity, a blend mode or a soft mask, the transparency
//! groups and the soft masks.
//!
//! An object that is not opaque, or that is painted within a group, is
//! painted on a canvas of its own, its capture, and then composited pixel
//! by pixel with the arithmetic of [`crate::transparency`] over the page or
//! over the image of the group it is in. An opaque object outside the
//! groups is painted as before.

use super::{Renderer, Stream};
use crate::color::{ColorSpace, Device};
use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::function::Function;
use crate::pdf::{Dict, Object};
use crate::raster::{Canvas, Capture};
use crate::transparency::{self as t, BlendMode, ONE, Pixel};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The most levels of transparency groups within groups, soft masks
/// included.
const MAX_NESTING: usize = 16;

/// The most pixels of the images of the groups and the soft masks of a
/// page, in pages.
pub(super) const MAX_PAGES_OF_GROUPS: u128 = 16;

/// Checks the nesting of transparency groups: `depth` levels.
pub(super) fn check_nesting(depth: usize) -> Result<()> {
    if depth > MAX_NESTING {
        return Err(Error::new("transparency groups nested too deeply"));
    }
    Ok(())
}

/// A soft mask: a value from 0 to 65535 for each pixel of its box, 0
/// outside it.
#[derive(Debug)]
pub(super) struct SoftMask {
    x0: usize,
    y0: usize,
    width: usize,
    height: usize,
    values: Vec<u16>,
}

impl SoftMask {
    fn at(&self, x: usize, y: usize) -> u16 {
        if x < self.x0 || y < self.y0 || x - self.x0 >= self.width || y - self.y0 >= self.height {
            return 0;
        }
        self.values[(y - self.y0) * self.width + (x - self.x0)]
    }
}

/// How an object, or a group, is composited: its constant opacity, its
/// blend mode, its soft mask, and whether the opacities are its shape
/// (`AIS`).
#[derive(Clone, Debug)]
pub(super) struct Params {
    alpha: u16,
    blend: BlendMode,
    mask: Option<Arc<SoftMask>>,
    shape: bool,
}

impl PartialEq for Params {
    fn eq(&self, o: &Params) -> bool {
        self.alpha == o.alpha
            && self.blend == o.blend
            && self.shape == o.shape
            && match (&self.mask, &o.mask) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

impl Params {
    /// Whether the object is painted as an opaque one is.
    fn opaque(&self) -> bool {
        self.alpha == ONE && self.blend == BlendMode::Normal && self.mask.is_none()
    }

    /// The opacity and the shape of a pixel of coverage, or group opacity,
    /// `alpha` and shape `shape` at `(x, y)`: the soft mask, then the
    /// constant opacity.
    fn apply(&self, x: usize, y: usize, alpha: u16, shape: u16) -> (u16, u16) {
        let masked = self
            .mask
            .as_ref()
            .map_or(alpha, |m| t::mul(alpha, m.at(x, y)));
        let alpha = t::mul(masked, self.alpha);
        let shape = if self.shape {
            let s = self
                .mask
                .as_ref()
                .map_or(shape, |m| t::mul(shape, m.at(x, y)));
            t::mul(s, self.alpha)
        } else {
            shape
        };
        (alpha, shape)
    }
}

/// The image of a transparency group, over its box of the canvas.
pub(super) struct Layer {
    x0: usize,
    y0: usize,
    width: usize,
    height: usize,
    /// The result so far.
    pixels: Vec<Pixel>,
    /// The opacity and the shape of the objects of the group alone.
    alpha: Vec<u16>,
    shape: Vec<u16>,
    /// The backdrop of a non-isolated group, which the group starts with
    /// and which is removed when it is composited.
    initial: Option<Vec<Pixel>>,
    knockout: bool,
}

impl Layer {
    fn index(&self, x: usize, y: usize) -> Option<usize> {
        (x >= self.x0 && y >= self.y0 && x - self.x0 < self.width && y - self.y0 < self.height)
            .then(|| (y - self.y0) * self.width + (x - self.x0))
    }

    fn get(&self, x: usize, y: usize) -> Pixel {
        self.index(x, y)
            .map_or(Pixel::default(), |i| self.pixels[i])
    }

    /// Composites an object of color `cs`, shape `shape` and opacity
    /// `alpha` at `(x, y)`.
    fn compose(
        &mut self,
        x: usize,
        y: usize,
        cs: [u16; 3],
        shape: u16,
        alpha: u16,
        mode: BlendMode,
    ) {
        let Some(i) = self.index(x, y) else { return };
        if self.knockout {
            let initial = self.initial.as_ref().map_or(Pixel::default(), |p| p[i]);
            self.pixels[i] = t::knockout(self.pixels[i], initial, cs, shape, alpha, mode);
            let kept = t::mul(ONE - shape, self.alpha[i]);
            self.alpha[i] = kept.saturating_add(alpha.min(shape));
        } else {
            self.pixels[i] = t::composite(self.pixels[i], cs, alpha, mode);
            self.alpha[i] = t::union(self.alpha[i], alpha);
        }
        self.shape[i] = t::union(self.shape[i], shape);
    }
}

/// What a group is drawn for: to be composited as an XObject, or as the
/// `G` of a soft mask over a box, with the backdrop of a luminosity mask.
pub(super) struct MaskSetup {
    bounds: (usize, usize, usize, usize),
    backdrop: Option<[u16; 3]>,
}

/// The attributes of a transparency group: `I` and `K`.
#[derive(Clone, Copy)]
pub(super) struct Attributes {
    isolated: bool,
    knockout: bool,
    cmyk: bool,
    explicit_cmyk: bool,
}

/// The transparency of the content being drawn: the images of its groups,
/// the captures kept for reuse, and the capture of a text object in
/// knockout waiting for more glyphs.
#[derive(Default)]
pub(super) struct Context {
    layers: Vec<Layer>,
    captures: Vec<(Canvas, Capture)>,
    pending: Option<(Params, Canvas, Capture)>,
}

impl Renderer<'_> {
    /// How the objects painted now are composited: with the stroking or
    /// the nonstroking opacity.
    fn params(&self, stroke: bool) -> Params {
        Params {
            alpha: if stroke {
                self.state.stroke_alpha
            } else {
                self.state.fill_alpha
            },
            blend: self.state.blend,
            mask: self.state.soft_mask.clone(),
            shape: self.state.alpha_is_shape,
        }
    }

    /// Paints an object with `f`, stroked or not: as it is, when it is
    /// opaque and outside the groups, or else on a capture that is then
    /// composited. The glyphs of a text object in knockout (`TK`) share
    /// one capture, composited at `ET` or when the parameters change.
    pub(super) fn painting(
        &mut self,
        stroke: bool,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if !self.paints() {
            return f(self);
        }
        if let Some(separation) = self.separation.as_mut() {
            if self.state.blend != BlendMode::Normal || self.state.soft_mask.is_some() {
                return Err(super::separation::unsupported(
                    "the selected transparency composition",
                ));
            }
            if separation.in_process_group()
                && (self.state.overprint.fill || self.state.overprint.stroke)
            {
                return Err(super::separation::unsupported(
                    "overprint in an isolated CMYK group",
                ));
            }
            let previous = std::mem::replace(&mut separation.stroke, stroke);
            let result = f(self);
            self.separation.as_mut().expect("the planar target").stroke = previous;
            return result;
        }
        let params = self.params(stroke);
        let text = self.text.is_some() && self.state.knockout_text;
        if self
            .transparency
            .pending
            .as_ref()
            .is_some_and(|(p, ..)| !(text && *p == params))
        {
            self.flush_pending();
        }
        if self.transparency.layers.is_empty() && params.opaque() {
            return f(self);
        }
        let (canvas, mut capture) = match self.transparency.pending.take() {
            Some((_, canvas, capture)) => (canvas, capture),
            None => self.new_capture(),
        };
        capture.set_union(text);
        let outer_canvas = std::mem::replace(&mut self.canvas, canvas);
        let outer_capture = self.capture.replace(capture);
        let result = f(self);
        let canvas = std::mem::replace(&mut self.canvas, outer_canvas);
        let capture = std::mem::replace(&mut self.capture, outer_capture).expect("the capture");
        if text {
            self.transparency.pending = Some((params, canvas, capture));
        } else {
            self.composite_capture(&params, canvas, capture);
        }
        result
    }

    /// A capture of the size of the canvas, white and empty.
    fn new_capture(&mut self) -> (Canvas, Capture) {
        let (width, height) = (self.width, self.height);
        match self.transparency.captures.pop() {
            Some((canvas, capture)) if capture.fits(width, height) => (canvas, capture),
            _ => (Canvas::new(width, height), Capture::new(width, height)),
        }
    }

    /// Composites the capture of a text object in knockout.
    pub(super) fn flush_pending(&mut self) {
        if let Some((params, canvas, capture)) = self.transparency.pending.take() {
            self.composite_capture(&params, canvas, capture);
        }
    }

    /// Composites each pixel of a capture over the group or the page, and
    /// keeps the capture for reuse.
    fn composite_capture(&mut self, params: &Params, canvas: Canvas, mut capture: Capture) {
        if let Some((x0, y0, x1, y1)) = capture.bounds() {
            for y in y0..y1 {
                for x in x0..x1 {
                    let a = capture.alpha(x, y);
                    if a == 0 {
                        continue;
                    }
                    let coverage = t::from_u8(a);
                    let (alpha, shape) = params.apply(x, y, coverage, coverage);
                    let i = (y * canvas.width + x) * 3;
                    let cs = [0, 1, 2].map(|k| t::from_u8(canvas.pixels[i + k]));
                    self.compose_at(x, y, cs, shape, alpha, params.blend);
                }
            }
        }
        capture.clear();
        self.transparency.captures.push((canvas, capture));
    }

    /// Composites a source pixel over the innermost group, or over the
    /// page, which is opaque.
    fn compose_at(
        &mut self,
        x: usize,
        y: usize,
        cs: [u16; 3],
        shape: u16,
        alpha: u16,
        mode: BlendMode,
    ) {
        match self.transparency.layers.last_mut() {
            Some(layer) => layer.compose(x, y, cs, shape, alpha, mode),
            None => {
                if alpha == 0 {
                    return;
                }
                let i = (y * self.canvas.width + x) * 3;
                let p = &mut self.canvas.pixels[i..i + 3];
                let cb = [0, 1, 2].map(|k| t::from_u8(p[k]));
                let cr = t::composite_over_page(cb, cs, alpha, mode);
                (0..3).for_each(|k| p[k] = t::to_u8(cr[k]));
            }
        }
    }

    /// The box of the clip, or of the canvas without a clip.
    fn clip_box(&self) -> (usize, usize, usize, usize) {
        match self.state.clip {
            Some(i) => self.clips.get(i).bounds().unwrap_or((0, 0, 0, 0)),
            None => (0, 0, self.width, self.height),
        }
    }

    /// The attributes of the `Group` of a form, if it is a transparency
    /// group. Its `CS` is read, and not used: groups are composited in RGB.
    pub(super) fn group_attributes(&mut self, dict: &Dict) -> Result<Option<Attributes>> {
        let Some(group) = self.doc.get(dict, "Group")? else {
            return Ok(None);
        };
        let Object::Dict(group) = self.doc.resolve(&group)? else {
            return Err(Error::new(format!("malformed Group {}", group.describe())));
        };
        if self
            .doc
            .get(&group, "S")?
            .as_ref()
            .and_then(Object::as_name)
            != Some(b"Transparency")
        {
            return Ok(None);
        }
        let flag = |key: &str| -> Result<bool> {
            match self.doc.get(&group, key)? {
                None => Ok(false),
                Some(Object::Bool(b)) => Ok(b),
                Some(other) => Err(Error::new(format!(
                    "malformed Group {key} {}",
                    other.describe()
                ))),
            }
        };
        let space = self.doc.get(&group, "CS")?;
        let explicit_cmyk = space.as_ref().and_then(Object::as_name) == Some(b"DeviceCMYK");
        let cmyk = if let Some(space) = space {
            let space = if self.separation.is_some() {
                ColorSpace::load_for_proof(self.doc, &space, &mut self.functions)?
            } else {
                ColorSpace::load_cached(self.doc, &space, &mut self.functions)?
            };
            matches!(space, ColorSpace::Device(Device::Cmyk))
        } else {
            true
        };
        let attributes = Attributes {
            isolated: flag("I")?,
            knockout: flag("K")?,
            cmyk,
            explicit_cmyk,
        };
        Ok(Some(attributes))
    }

    /// Runs the content of a form with `f`: within a transparency group if
    /// it is one (`group`) or the `G` of a soft mask (`mask`), else as it
    /// is. A group is composited when its content is drawn; the image of a
    /// soft mask's group is returned.
    pub(super) fn run_group(
        &mut self,
        group: Option<Attributes>,
        mask: Option<MaskSetup>,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<Option<Layer>> {
        if group.is_none() && mask.is_none() {
            return f(self).map(|()| None);
        }
        let params = self.params(false);
        let mut isolated_process = false;
        if self.separation.is_some() && self.paints() {
            let direct = group
                .is_some_and(|attrs| attrs.cmyk && !attrs.isolated && !attrs.knockout)
                && mask.is_none()
                && params.opaque();
            isolated_process = group
                .is_some_and(|attrs| attrs.explicit_cmyk && attrs.isolated && !attrs.knockout)
                && mask.is_none()
                && params.mask.is_none()
                && params.blend == BlendMode::Normal
                && !self.state.overprint.fill
                && !self.state.overprint.stroke;
            if !direct && !isolated_process {
                return Err(super::separation::unsupported(
                    "a transparency group requiring separate compositing",
                ));
            }
        }
        check_nesting(self.group_depth + 1)?;
        self.group_depth += 1;
        // The content starts with the transparency of the initial state.
        self.state.fill_alpha = ONE;
        self.state.stroke_alpha = ONE;
        self.state.blend = BlendMode::Normal;
        self.state.soft_mask = None;
        let result = if isolated_process {
            self.isolated_process_group(params.alpha, f).map(|()| None)
        } else {
            self.group_content(group, mask, &params, f)
        };
        self.group_depth -= 1;
        result
    }

    fn isolated_process_group(
        &mut self,
        opacity: u16,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let bounds = self.clip_box();
        self.reserve_group_pixels(
            bounds.2.saturating_sub(bounds.0),
            bounds.3.saturating_sub(bounds.1),
        )?;
        self.separation
            .as_mut()
            .expect("the planar target")
            .begin_process_group(bounds)?;
        let result = f(self);
        self.separation
            .as_mut()
            .expect("the planar target")
            .end_process_group(result.is_ok().then_some(opacity));
        result
    }

    fn reserve_group_pixels(&mut self, width: usize, height: usize) -> Result<()> {
        self.group_pixels += width as u128 * height as u128;
        if self.group_pixels > self.group_pixel_limit {
            return Err(Error::new("transparency groups too large"));
        }
        Ok(())
    }

    fn group_content(
        &mut self,
        group: Option<Attributes>,
        mask: Option<MaskSetup>,
        params: &Params,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<Option<Layer>> {
        let attributes = group.unwrap_or(Attributes {
            isolated: true,
            knockout: false,
            cmyk: false,
            explicit_cmyk: false,
        });
        let in_knockout = self.transparency.layers.last().is_some_and(|l| l.knockout);
        // A non-isolated group that is not knockout and is composited as
        // an opaque object is the same as its content drawn directly.
        let direct = mask.is_none()
            && !attributes.isolated
            && !attributes.knockout
            && params.opaque()
            && !in_knockout;
        if !self.paints() || direct {
            return f(self).map(|()| None);
        }
        self.flush_pending();
        let (bounds, backdrop) = match &mask {
            Some(m) => (m.bounds, m.backdrop),
            None => (self.clip_box(), None),
        };
        let (x0, y0, x1, y1) = bounds;
        let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        self.reserve_group_pixels(width, height)?;
        let count = width * height;
        let initial = (!attributes.isolated && mask.is_none()).then(|| {
            (0..count)
                .map(|i| self.backdrop_at(x0 + i % width, y0 + i / width))
                .collect::<Vec<_>>()
        });
        let start = match (&initial, backdrop) {
            (Some(initial), _) => initial.clone(),
            (None, Some(color)) => vec![Pixel { color, alpha: ONE }; count],
            (None, None) => vec![Pixel::default(); count],
        };
        self.transparency.layers.push(Layer {
            x0,
            y0,
            width,
            height,
            pixels: start,
            alpha: vec![0; count],
            shape: vec![0; count],
            initial,
            knockout: attributes.knockout,
        });
        let result = f(self);
        self.flush_pending();
        let layer = self
            .transparency
            .layers
            .pop()
            .expect("the layer of the group");
        result?;
        if mask.is_some() {
            return Ok(Some(layer));
        }
        self.composite_layer(&layer, params);
        Ok(None)
    }

    /// The pixel of the backdrop of a group at `(x, y)`: of the innermost
    /// group, or of the page, opaque.
    fn backdrop_at(&self, x: usize, y: usize) -> Pixel {
        match self.transparency.layers.last() {
            Some(layer) => layer.get(x, y),
            None => {
                let i = (y * self.canvas.width + x) * 3;
                Pixel {
                    color: [0, 1, 2].map(|k| t::from_u8(self.canvas.pixels[i + k])),
                    alpha: ONE,
                }
            }
        }
    }

    /// Composites the image of a group as one object (ISO 32000-2 11.4):
    /// without its backdrop if it is non-isolated (11.4.8).
    fn composite_layer(&mut self, layer: &Layer, params: &Params) {
        for i in 0..layer.width * layer.height {
            let (x, y) = (layer.x0 + i % layer.width, layer.y0 + i / layer.width);
            let shape = layer.shape[i];
            let (color, alpha) = match &layer.initial {
                Some(initial) => {
                    let alpha = layer.alpha[i];
                    if alpha == 0 {
                        continue;
                    }
                    (
                        t::remove_backdrop(layer.pixels[i].color, initial[i], alpha),
                        alpha,
                    )
                }
                None => (layer.pixels[i].color, layer.pixels[i].alpha),
            };
            if alpha == 0 && shape == 0 {
                continue;
            }
            let (alpha, shape) = params.apply(x, y, alpha, shape);
            self.compose_at(x, y, color, shape, alpha, params.blend);
        }
    }

    /// The soft mask of the `SMask` dictionary of a `gs` (ISO 32000-2
    /// 11.6.5.2): its group `G` drawn once under the CTM, over the box of
    /// the clip; none when nothing is painted.
    pub(super) fn soft_mask(&mut self, dict: &Dict) -> Result<Option<Arc<SoftMask>>> {
        let luminosity = match self.doc.get(dict, "S")?.as_ref().and_then(Object::as_name) {
            Some(b"Alpha") => false,
            Some(b"Luminosity") => true,
            _ => {
                let s = self.doc.get(dict, "S")?;
                return Err(Error::new(format!(
                    "unsupported SMask S {}",
                    s.map_or("none".into(), |s| s.describe())
                )));
            }
        };
        let stream = match self.doc.get(dict, "G")? {
            Some(Object::Stream(s)) => s,
            _ => return Err(Error::new("an SMask without a form G")),
        };
        let backdrop = if luminosity {
            Some(self.mask_backdrop(dict, &stream.dict)?)
        } else {
            None
        };
        let transfer = match self.doc.get(dict, "TR")? {
            None => None,
            Some(Object::Name(n)) if n == b"Identity" => None,
            Some(f) => {
                let f = Function::load(self.doc, &f)?;
                if f.inputs() != 1 || f.outputs() != 1 {
                    return Err(Error::new("an SMask TR of other than one input and output"));
                }
                Some(f)
            }
        };
        let bounds = self.clip_box();
        let Some(layer) = self.mask_form(&stream, MaskSetup { bounds, backdrop })? else {
            return Ok(None);
        };
        let mut transferred = BTreeMap::new();
        let values = layer
            .pixels
            .iter()
            .map(|p| {
                let m = if luminosity {
                    t::luminosity(p.color)
                } else {
                    p.alpha
                };
                match &transfer {
                    None => Ok(m),
                    Some(f) => {
                        if let Some(&v) = transferred.get(&m) {
                            return Ok(v);
                        }
                        let v = f
                            .eval(&[t::to_fixed(m)])?
                            .first()
                            .copied()
                            .map_or(0, t::from_fixed);
                        transferred.insert(m, v);
                        Ok(v)
                    }
                }
            })
            .collect::<Result<Vec<u16>>>()?;
        Ok(Some(Arc::new(SoftMask {
            x0: layer.x0,
            y0: layer.y0,
            width: layer.width,
            height: layer.height,
            values,
        })))
    }

    /// The backdrop `BC` of a luminosity mask in RGB: in the color space
    /// `CS` of the group of `G`, else in the device space of its number of
    /// components; black without `BC`.
    fn mask_backdrop(&mut self, dict: &Dict, form: &Dict) -> Result<[u16; 3]> {
        let Some(bc) = self.doc.get(dict, "BC")? else {
            return Ok([0; 3]);
        };
        let values = match bc.as_array() {
            Some(values) => values
                .iter()
                .map(|v| self.doc.number(v))
                .collect::<Result<Vec<Fixed>>>()?,
            None => return Err(Error::new(format!("malformed SMask BC {}", bc.describe()))),
        };
        let space = match self.doc.get_dict(form, "Group")? {
            Some(group) => self.doc.get(&group, "CS")?,
            None => None,
        };
        let space = match space {
            Some(cs) => ColorSpace::load_cached(self.doc, &cs, &mut self.functions)?,
            None => match values.len() {
                1 => ColorSpace::Device(Device::Gray),
                3 => ColorSpace::Device(Device::Rgb),
                4 => ColorSpace::Device(Device::Cmyk),
                n => return Err(Error::new(format!("SMask BC of {n} components"))),
            },
        };
        let rgb = space
            .scn("BC", &values, self.state.rendering)?
            .unwrap_or([0; 3]);
        Ok(rgb.map(t::from_u8))
    }

    /// Draws the `G` of a soft mask: a form outside the text object.
    fn mask_form(&mut self, stream: &Stream, setup: MaskSetup) -> Result<Option<Layer>> {
        let text = self.text.take();
        let text_clip = std::mem::take(&mut self.text_clip);
        let result = self.form_with(stream, None, Some(setup));
        self.text = text;
        self.text_clip = text_clip;
        result
    }
}
