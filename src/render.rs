//! Interpreting a page's content into an image (docs/adr/0003).

use crate::clip::ClipStack;
use crate::color::{ColorSpace, Device, Rendering};
use crate::content::{self, Components, GlyphKind, Op, Operator, Text, TextItem, ext_gstate};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, div_round, div_round_i64, isqrt, round_shift};
use crate::font::type3::{GlyphProcedure, Type3};
use crate::font::{
    Font, FontCache, Plan as GlyphPlan, SYSTEM_FONT_DEPENDENCE, Segment, is_blank_text,
    is_system_warning, missing_glyph_warning,
};
use crate::pdf::Object;
use crate::pdf::{Annotation, Dict, Document, Page, Ref, Stream};
use crate::picture::{self, Mapping, Picture, PictureCache, PictureKey};
use crate::raster::{
    Canvas, Cap, Capture, Coord, DASH_UNIT, FillRule, Frame, Join, Path, PathOf, Point, Scan,
    Scratch, Stroke, StrokeScratch, StrokeScratchOf, signed_area, stroke_into,
    stroke_mapped_hairline, stroke_styled_into,
};
use crate::transparency::BlendMode;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[cfg(test)]
pub(crate) mod drawn;
mod fallback;
mod geometry;
mod group;
mod measure;
mod mesh;
mod pattern;
mod proof;
mod separation;
pub(crate) use separation::catalog_output_profile;
mod shading;
mod text_context;

pub(crate) use fallback::FallbackNotice;
use fallback::{Marking, Plan};
pub use geometry::PageGeometry;
pub(crate) use geometry::PageLayout;
pub use proof::{ProofImage, ProofPage};
use separation::{Ink, Overprint, Separation};
pub use separation::{Planar, Plane};

/// The largest number of pixels of a page (docs/adr/0007).
const MAX_PIXELS: u128 = 1 << 28;

/// The most levels of forms within forms, the page being level 0
/// (docs/adr/0027).
pub(crate) const MAX_FORM_DEPTH: usize = 8;
/// The most levels of Type3 glyphs within Type3 glyphs (docs/adr/0075).
const MAX_TYPE3_DEPTH: usize = 8;
// The limits on the forms placed in a page, the bytes of their contents,
// the nesting of q (the q of a form included) and the clips that are
// alive at once (docs/adr/0030).
pub(crate) const MAX_FORMS_IN_PAGE: usize = 4096;
pub(crate) const MAX_FORM_BYTES_IN_PAGE: usize = 1 << 26;
pub(crate) const MAX_Q_DEPTH: usize = 64;
const MAX_CLIPS: usize = 16;
/// The most flattened outline points retained by one text clip (docs/adr/0040).
const MAX_TEXT_CLIP_POINTS: usize = 1 << 20;
const DEFAULT_PATH_FLATNESS: Fixed = Fixed::from_raw(crate::raster::FLATNESS << 24);

/// The size of the image of a page: the size of the MediaBox times dpi / 72,
/// rounded up, computed exactly from the Q32.32 values.
pub fn page_size(media_box: &[Fixed; 4], dpi: u32) -> Result<(usize, usize)> {
    page_size_with_unit(media_box, dpi, Fixed::ONE)
}

/// The selected box's width and height, before applying page rotation.
fn page_size_with_unit(bounds: &[Fixed; 4], dpi: u32, user_unit: Fixed) -> Result<(usize, usize)> {
    let pixels = |lo: Fixed, hi: Fixed| -> Result<u128> {
        let delta = i128::from(hi.raw()) - i128::from(lo.raw());
        let points = Fixed::from_wide(round_shift(delta * i128::from(user_unit.raw()), 32))?;
        let points = u128::try_from(points.raw()).map_err(|_| Error::overflow())?;
        Ok((points * u128::from(dpi)).div_ceil(72u128 << 32))
    };
    let width = pixels(bounds[0], bounds[2])?;
    let height = pixels(bounds[1], bounds[3])?;
    if width == 0 || height == 0 {
        return Err(Error::new("the page has no area"));
    }
    if width * height > MAX_PIXELS {
        return Err(Error::new(format!(
            "the image of the page is too large: {width} × {height} pixels"
        )));
    }
    Ok((width as usize, height as usize))
}

/// The matrix from the default user space to the device space of the image:
/// `[s 0 0 −s −s·llx s·ury]` with `s = dpi / 72`.
pub fn device_matrix(media_box: &[Fixed; 4], dpi: u32) -> Result<Matrix> {
    page_matrix(*media_box, dpi, Fixed::ONE, 0)
}

/// The initial CTM for the selected box, with a top-left device origin.
fn page_matrix(
    [x0, y0, x1, y1]: [Fixed; 4],
    dpi: u32,
    user_unit: Fixed,
    rotation: u16,
) -> Result<Matrix> {
    let s = Fixed::from_wide(div_round(i128::from(dpi) * i128::from(user_unit.raw()), 72))?;
    let neg = s.checked_neg()?;
    let z = Fixed::ZERO;
    let origin = |v| s.checked_mul(v)?.checked_neg();
    let matrix = match rotation {
        0 => [s, z, z, neg, origin(x0)?, s.checked_mul(y1)?],
        90 => [z, s, s, z, origin(y0)?, origin(x0)?],
        180 => [neg, z, z, s, s.checked_mul(x1)?, origin(y0)?],
        270 => [z, neg, neg, z, s.checked_mul(y1)?, s.checked_mul(x1)?],
        _ => return Err(Error::new("invalid page rotation")),
    };
    Ok(Matrix::new(matrix))
}

/// A point of user space in device space, in units of 1/256 pixel.
pub fn to_device(ctm: &Matrix, x: Fixed, y: Fixed) -> Result<Point> {
    let (dx, dy) = ctm.apply(x, y)?;
    let unit = |v: Fixed| i32::try_from(v.to_units(8)).map_err(|_| Error::overflow());
    Ok((unit(dx)?, unit(dy)?))
}

/// [`to_device`] of a point that [`fits_in_device`] has shown to fit: the
/// same sum and the same two roundings, without the checks.
#[inline]
pub fn to_device_fitting(m: &Matrix, x: Fixed, y: Fixed) -> Point {
    let (x, y) = (i128::from(x.raw()), i128::from(y.raw()));
    let map = |p: Fixed, q: Fixed, t: Fixed| {
        let sum = i128::from(p.raw()) * x + i128::from(q.raw()) * y + (i128::from(t.raw()) << 32);
        let raw = round_shift(sum, 32) as i64;
        round_shift_i64(raw, 24) as i32
    };
    (map(m.a, m.c, m.e), map(m.b, m.d, m.f))
}

/// [`round_shift`] of an i64.
#[inline]
fn round_shift_i64(v: i64, s: u32) -> i64 {
    let q = v >> s;
    let r = v - (q << s);
    let half = 1i64 << (s - 1);
    if r > half || (r == half && q & 1 == 1) {
        q + 1
    } else {
        q
    }
}

/// Whether [`to_device`] maps every point of `segments` through `m`
/// without an overflow, shown by bounds: with X and Y the largest absolute
/// values of the coordinates, `|a x + c y + e|` is at most `|a| X + |c| Y +
/// |e|`, the rounding to 2^-32 adds at most one unit, and the rounding to
/// 1/256 pixel one more, which must stay below 2^31 (docs/adr/0015). If the
/// bounds do not show it, the points may still fit.
pub fn fits_in_device(m: &Matrix, segments: &[Segment]) -> bool {
    fits_with_extent(m, crate::font::extent(segments))
}

/// [`fits_in_device`] from the largest absolute values of the coordinates.
fn fits_with_extent(m: &Matrix, extent: (u64, u64)) -> bool {
    fits_within(m, extent, i64::from(i32::MAX))
}

/// The upper bounds of `|p x + q y + t|` in units of 2^-64 for x and y
/// within `extent` (docs/adr/0015, 0128).
fn affine_bounds(m: &Matrix, (mx, my): (u64, u64)) -> (Option<u128>, Option<u128>) {
    let bound = |p: Fixed, q: Fixed, t: Fixed| -> Option<u128> {
        let px = u128::from(p.raw().unsigned_abs()).checked_mul(u128::from(mx))?;
        let qy = u128::from(q.raw().unsigned_abs()).checked_mul(u128::from(my))?;
        px.checked_add(qy)?
            .checked_add(u128::from(t.raw().unsigned_abs()) << 32)
    };
    (bound(m.a, m.c, m.e), bound(m.b, m.d, m.f))
}

/// Whether precomputed `affine_bounds` stay within `reach` device units.
fn bounds_within((bx, by): (Option<u128>, Option<u128>), reach: i64) -> bool {
    if reach < 2 {
        return false;
    }
    // raw ≤ S / 2^32 + 1 and units ≤ raw / 2^24 + 1 ≤ reach.
    let limit: u128 = (((reach as u128 - 1) << 24) - 1) << 32;
    bx.is_some_and(|b| b <= limit) && by.is_some_and(|b| b <= limit)
}

/// [`fits_with_extent`] with every unit at most `reach` in size: the
/// points of a stroked glyph leave room for the margin of its stroke
/// (docs/adr/0022).
fn fits_within(m: &Matrix, extent: (u64, u64), reach: i64) -> bool {
    bounds_within(affine_bounds(m, extent), reach)
}

/// The margin around the points of a path that holds the polygons
/// of its stroke: the quadrilaterals reach `half` from the segments, the
/// miters at most 10 · half from the vertices, and the rounding a few units
/// (docs/adr/0022).
fn stroke_margin(half: i64) -> i64 {
    16 * half + 16
}

/// Whether a CTM keeps angles: a rotation or a reflection with one scale
/// (docs/adr/0003). The strokes under one are scaled in device space;
/// the others are built in user space (docs/adr/0027).
fn keeps_angles(ctm: &Matrix) -> Result<bool> {
    Ok((ctm.a == ctm.d && ctm.b.checked_neg()? == ctm.c)
        || (ctm.a.checked_neg()? == ctm.d && ctm.b == ctm.c))
}

/// The scale of a stroke: `sqrt(|det CTM|)`, by which the widths and the
/// dashes of user space go to device space. The CTM keeps angles; another
/// is an error (docs/adr/0003).
fn stroke_scale(ctm: &Matrix) -> Result<Fixed> {
    if !keeps_angles(ctm)? {
        return Err(Error::new(
            "unsupported stroke with a CTM that does not keep angles",
        ));
    }
    ctm.det()?.abs()?.sqrt()
}

/// An upper bound of the scale of a CTM, `sqrt(a² + b² + c² + d²)`, as a
/// Q32.32 raw value: the integer square root of the sum, which is at most
/// it, plus 1 (docs/adr/0027). By it, a length of user space is at most
/// that many pixels per unit, whatever its direction.
fn scale_bound(ctm: &Matrix) -> u128 {
    let sq = |v: Fixed| u128::from(v.raw().unsigned_abs()).pow(2);
    let sum = [ctm.a, ctm.b, ctm.c, ctm.d]
        .iter()
        .fold(0u128, |sum, &v| sum.saturating_add(sq(v)));
    isqrt(sum) + 1
}

/// The flatness of the curves of user space under a CTM: the largest
/// second difference, in units of 2^−32, that the bound of the scale maps
/// to 1/16 pixel or less: `2^60 / bound` (docs/adr/0027).
fn user_flatness(bound: u128) -> i64 {
    ((1u128 << 60) / bound).min(i64::MAX as u128) as i64
}

/// The least period of a dash array in user space under a CTM: the one
/// that the bound of the scale maps to 1/16 pixel, so `period · bound ≥
/// 2^60` (docs/adr/0027).
fn user_period_is_long_enough(period: i128, bound: u128) -> bool {
    period >= 0 && (period as u128).saturating_mul(bound) >= 1 << 60
}

/// The largest absolute value of the coordinates of the points of a path
/// of user space that the stroke's arithmetic takes: below 2^62, so that
/// the differences of two coordinates fit in i64 (docs/adr/0027).
const USER_REACH: i64 = (1 << 62) - 1;

/// Half the width of a stroke in device space, in units of 1/256 pixel. The
/// CTM keeps angles; a line width of 0 is one pixel (ISO 32000-1 8.4.3.2).
pub fn stroke_half_width(ctm: &Matrix, width: Fixed) -> Result<i64> {
    half_width(width, stroke_scale(ctm)?)
}

/// [`stroke_half_width`] from the scale of the stroke.
fn half_width(width: Fixed, scale: Fixed) -> Result<i64> {
    if width == Fixed::ZERO {
        return Ok(128);
    }
    // The width in pixels, in units of 2^-7, is half of it in units of 1/256.
    Ok(width.checked_mul(scale)?.to_units(7).max(1))
}

/// A length of a dash array or its phase in device space, in units of
/// 2^−16 device units, rounded to the nearest, ties to even
/// (docs/adr/0025).
fn dash_length(value: Fixed, scale: Fixed) -> Result<i64> {
    Ok(value.checked_mul(scale)?.to_units(8 + 16))
}

/// The least period of a dash array in device space: 1/16 pixel
/// (docs/adr/0025).
const MIN_DASH_PERIOD: i128 = 16 * DASH_UNIT as i128;

#[derive(Clone)]
struct GraphicsState {
    ctm: Matrix,
    line_width: Fixed,
    path_flatness: Fixed,
    // The caps (J), the joins (j) with the miter limit (M), and the dash
    // array with its phase (d), in user space (docs/adr/0025, 0027). The
    // array is shared, so that saving the state allocates nothing.
    cap: Cap,
    line_join: i64,
    miter_limit: Fixed,
    dash: Arc<[Fixed]>,
    dash_phase: Fixed,
    // The colors of the fill and the stroke, or their patterns; none when
    // the space paints nothing (docs/adr/0065, 0072).
    fill: Option<Paint>,
    fill_space: Space,
    stroke: Option<Paint>,
    stroke_space: Space,
    // The components of the colors whose spaces take the rendering, so
    // that a new intent converts them again (docs/adr/0066).
    fill_values: Option<Components>,
    stroke_values: Option<Components>,
    overprint: Overprint,
    // The rendering intent and the black point compensation
    // (docs/adr/0066).
    rendering: Rendering,
    // The transparency of the state (docs/adr/0073): the constant
    // opacities of the strokes (CA) and of the other painting (ca) from 0
    // to 65535, the blend mode, the soft mask, whether the opacities are
    // shape (AIS), and whether a text object is in knockout (TK).
    stroke_alpha: u16,
    fill_alpha: u16,
    blend: BlendMode,
    soft_mask: Option<Arc<group::SoftMask>>,
    alpha_is_shape: bool,
    knockout_text: bool,
    // The index of the clip's mask in the workspace's stack, or none
    // (docs/adr/0027).
    clip: Option<usize>,
    // How many clips are alive in this state, counted also when the masks
    // are not made, and whether this state made its own: a clip of the
    // same state replaces its mask (docs/adr/0030).
    clips: usize,
    own_clip: bool,
    // The text state (ISO 32000-1 9.3): the font and its size, the
    // horizontal scaling (Tz / 100) and the rendering mode.
    font: Option<Arc<Font>>,
    font_size: Fixed,
    h_scale: Fixed,
    render_mode: i64,
    character_spacing: Fixed,
    // Applies to a single-byte code 32, independently of its mapped CID.
    word_spacing: Fixed,
    leading: Fixed,
    rise: Fixed,
}

/// What a fill or a stroke paints: a color, or a pattern (docs/adr/0072).
#[derive(Clone, Debug)]
enum Paint {
    Rgb([u8; 3]),
    Ink(Arc<Ink>),
    Pattern(Arc<pattern::Fill>),
}

/// The color space of the fill or the stroke: a space of colors, or the
/// Pattern space with its base for uncolored patterns (docs/adr/0072).
#[derive(Clone, Debug)]
enum Space {
    Color(ColorSpace),
    Pattern(Option<ColorSpace>),
}

impl Space {
    /// The color of `sc`, `SC`, `scn` or `SCN` (`op`) with numbers.
    fn color(&self, op: &str, values: &[Fixed], rendering: Rendering) -> Result<Option<Paint>> {
        let color = match self {
            Space::Color(space) if op.eq_ignore_ascii_case("sc") => {
                space.sc(op, values, rendering)?
            }
            Space::Color(space) => space.scn(op, values, rendering)?,
            Space::Pattern(_) => {
                return Err(Error::new(format!(
                    "{op} without a pattern in a Pattern color space"
                )));
            }
        };
        Ok(color.map(Paint::Rgb))
    }

    /// The components of a color to keep: those of a space that takes the
    /// rendering (docs/adr/0066).
    fn kept(&self, values: &[Fixed]) -> Option<Components> {
        match self {
            Space::Color(space) => kept(space, values),
            Space::Pattern(_) => None,
        }
    }
}

impl GraphicsState {
    fn separation(ctm: Matrix) -> Result<Self> {
        let mut state = Self::initial(ctm)?;
        let black = Arc::new(Ink::black());
        state.fill = Some(Paint::Ink(black.clone()));
        state.stroke = Some(Paint::Ink(black));
        Ok(state)
    }

    /// The initial graphics state under a CTM (ISO 32000-2 8.4.1).
    fn initial(ctm: Matrix) -> Result<GraphicsState> {
        Ok(GraphicsState {
            ctm,
            line_width: Fixed::ONE,
            path_flatness: DEFAULT_PATH_FLATNESS,
            cap: Cap::Butt,
            line_join: 0,
            miter_limit: Fixed::from_int(10)?,
            dash: Arc::from([]),
            dash_phase: Fixed::ZERO,
            fill: Some(Paint::Rgb([0, 0, 0])),
            fill_space: Space::Color(ColorSpace::Device(Device::Gray)),
            stroke: Some(Paint::Rgb([0, 0, 0])),
            stroke_space: Space::Color(ColorSpace::Device(Device::Gray)),
            fill_values: None,
            stroke_values: None,
            overprint: Overprint::default(),
            rendering: Rendering::DEFAULT,
            stroke_alpha: crate::transparency::ONE,
            fill_alpha: crate::transparency::ONE,
            blend: BlendMode::Normal,
            soft_mask: None,
            alpha_is_shape: false,
            knockout_text: true,
            clip: None,
            clips: 0,
            own_clip: false,
            font: None,
            font_size: Fixed::ZERO,
            h_scale: Fixed::ONE,
            render_mode: 0,
            character_spacing: Fixed::ZERO,
            word_spacing: Fixed::ZERO,
            leading: Fixed::ZERO,
            rise: Fixed::ZERO,
        })
    }
}

#[derive(Clone, Copy)]
struct TextMatrices {
    position: Matrix,
    line: Matrix,
}

impl TextMatrices {
    fn new(matrix: Matrix) -> Self {
        Self {
            position: matrix,
            line: matrix,
        }
    }
}

struct SavedState {
    graphics: GraphicsState,
    text: Option<TextMatrices>,
}

/// How the substitutes of a font draw a code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drawing {
    NoGlyph,
    EmptyOutline,
    Outline,
}

impl Drawing {
    /// The drawing of a code by these outlines of glyphs.
    fn of<'a>(outlines: impl IntoIterator<Item = &'a [Segment]>) -> Self {
        outlines
            .into_iter()
            .fold(Self::NoGlyph, |drawing, outline| {
                if outline.is_empty() && drawing != Self::Outline {
                    Self::EmptyOutline
                } else {
                    Self::Outline
                }
            })
    }
}

/// What is wrong on the separations with the glyph of a code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GlyphFault {
    /// The code selects the `.notdef` glyph of an embedded font.
    Notdef,
    /// The font is not embedded, and the substitutes have no glyph for the
    /// code, so nothing is drawn.
    Missing,
    /// The font is not embedded, and a substitute stands for its glyph.
    Substituted,
}

struct Renderer<'a> {
    doc: &'a Document,
    cache: &'a FontCache,
    pictures: &'a PictureCache,
    // The resources of the page, or of the form being drawn
    // (docs/adr/0027).
    resources: Cow<'a, Dict>,
    page_resources: &'a Dict,
    canvas: Canvas,
    separation: Option<Separation>,
    // The opacities of the object being painted on `canvas` when it is
    // composited with transparency, the transparency of the content, the
    // levels of the groups that the content is within, and the pixels of
    // the images of the groups of the page with their limit
    // (docs/adr/0073).
    capture: Option<Capture>,
    transparency: group::Context,
    group_depth: usize,
    group_pixels: u128,
    group_pixel_limit: u128,
    // The size of the image, and its frame, beyond which a curve is one
    // segment (docs/adr/0022).
    width: usize,
    height: usize,
    frame: Frame,
    state: GraphicsState,
    stack: Vec<SavedState>,
    path: Path,
    // The two matrices are live only between BT and ET.
    text: Option<TextMatrices>,
    text_clip: Path,
    // The fonts of the resources, read once per page.
    fonts: BTreeMap<Vec<u8>, Arc<Font>>,
    // The warnings of the fonts drawn with a substitute, with the operator
    // that chose them (docs/adr/0067).
    substitutions: Vec<(usize, String)>,
    // The ColorSpace dictionaries of the resources of the page and of its
    // forms that are indirect references, resolved once per page
    // (docs/adr/0057).
    color_spaces: BTreeMap<Ref, Result<ResolvedColorSpaces>>,
    // The functions of the color spaces read in the page, by their object
    // (docs/adr/0065).
    functions: crate::function::Cache,
    // How many forms the content being drawn is within (docs/adr/0027).
    form_depth: usize,
    // How many Type3 glyphs the content being drawn is within, and
    // whether one of them is a `d1` glyph, whose colors are ignored
    // (docs/adr/0075).
    type3_depth: usize,
    uncolored: bool,
    // The map of the default space of the content being drawn, on which
    // the matrices of its patterns are, and how many cells of tiling
    // patterns the content is within (docs/adr/0072).
    pattern_base: Matrix,
    pattern_depth: usize,
    // The forms placed in the page so far and the bytes of their contents
    // (docs/adr/0030).
    forms: usize,
    form_bytes: usize,
    // Whether pixels are drawn; without it, the page is only interpreted.
    paint: bool,
    // How many marked-content sections are open, and the depth at which
    // the outermost hidden section of optional content opened, or that of
    // a hidden form or image; within it, nothing is painted, but the
    // state, the clips and the text positions change (docs/adr/0074).
    marked_depth: usize,
    hidden_from: Option<usize>,
    // The buffers that the glyphs, the strokes and the fills of the page
    // reuse (docs/adr/0013).
    glyph: Path,
    outline: Path,
    scratch: Scratch,
    segments: Vec<Segment>,
    // The disc and the dash of the strokes of the page's paths, and the
    // dash array in device space (docs/adr/0025).
    strokes: StrokeScratch,
    dash: Vec<i64>,
    // The page's path in user space, built beside the device path under
    // a CTM that does not keep angles, the outline of its stroke, and the
    // disc and the dash of those strokes (docs/adr/0027).
    user_path: PathOf<i64>,
    user_outline: PathOf<i64>,
    user_strokes: StrokeScratchOf<i64>,
    // The masks of the clips, and the rule of a W or W* waiting for the
    // operator that ends the path (docs/adr/0027).
    clips: ClipStack,
    pending_clip: Option<FillRule>,
    // The parallelogram of an image or the BBox of a form (docs/adr/0027).
    quad: Path,
    marking: Marking,
    op_number: usize,
    op_offset: usize,
    form_bounds: Option<([Point; 4], Option<u32>)>,
    // While the glyphs of a text object are measured before it is drawn,
    // the glyphs so far; the plans of the glyphs drawn by Unicode of the
    // text object being drawn, by their serial numbers in it
    // (docs/adr/0077).
    measure: Option<Measure>,
    glyph_plans: Vec<Option<GlyphPlan>>,
    glyph_serial: usize,
}

/// The glyphs of a text object measured before it is drawn: those kept,
/// up to the limit, and whether one of them may be shaped
/// (docs/adr/0077).
#[derive(Default)]
struct Measure {
    glyphs: Vec<text_context::Glyph>,
    count: usize,
    shaped: bool,
}

fn thousandth(value: Fixed) -> Result<Fixed> {
    value.checked_div(Fixed::from_int(1000)?)
}

fn outline_point_limit() -> Error {
    Error::new("text clip exceeds the outline point limit")
}

/// The outline without its contours of no area, whose points, and those of
/// the curves, are on one line; `None` if it has none of them.
fn with_area(outline: &[Segment]) -> Option<Vec<Segment>> {
    let starts = |segment: &Segment| matches!(segment, Segment::Move(..));
    let contours = || outline.chunk_by(|_, next| !starts(next));
    contours().any(is_flat).then(|| {
        contours()
            .filter(|contour| !is_flat(contour))
            .flatten()
            .copied()
            .collect()
    })
}

fn is_flat(contour: &[Segment]) -> bool {
    let mut points = contour.iter().flat_map(|segment| {
        let (points, count) = match *segment {
            Segment::Move(x, y) | Segment::Line(x, y) => ([(x, y); 3], 1),
            Segment::Curve([x1, y1, x2, y2, x3, y3]) => ([(x1, y1), (x2, y2), (x3, y3)], 3),
            Segment::Close => ([(Fixed::ZERO, Fixed::ZERO); 3], 0),
        };
        points.into_iter().take(count)
    });
    let Some((x0, y0)) = points.next() else {
        return true;
    };
    // A contour too large for these differences is no mark of a font.
    let from = |(x, y): (Fixed, Fixed)| {
        let difference = |a: Fixed, b: Fixed| a.raw().checked_sub(b.raw()).map(i128::from);
        Some((difference(x, x0)?, difference(y, y0)?))
    };
    let mut along = points.map(from).skip_while(|&d| d == Some((0, 0)));
    match along.next() {
        None => true,
        Some(None) => false,
        Some(Some((dx, dy))) => along.all(|d| d.is_some_and(|(x, y)| x * dy == y * dx)),
    }
}

/// Specialized outline tracing for the common fitting non-clipping path
/// without per-segment error or point-limit checks.
fn trace_outline_fitting(
    outline: &[Segment],
    path: &mut Path,
    m: &Matrix,
    frame: &Frame,
    flatness: i64,
) {
    for segment in outline {
        match *segment {
            Segment::Move(x, y) => path.move_to(to_device_fitting(m, x, y)),
            Segment::Line(x, y) => path.line_to(to_device_fitting(m, x, y)),
            Segment::Curve([x1, y1, x2, y2, x3, y3]) => {
                path.curve_to_flat_within(
                    to_device_fitting(m, x1, y1),
                    to_device_fitting(m, x2, y2),
                    to_device_fitting(m, x3, y3),
                    frame,
                    flatness,
                );
            }
            Segment::Close => path.close(),
        }
    }
}

fn trace_outline<C: Coord>(
    outline: &[Segment],
    path: &mut PathOf<C>,
    build: bool,
    point: impl Fn(Fixed, Fixed) -> Result<(C, C)>,
    max_points: usize,
    curve: impl Fn(&mut PathOf<C>, [(C, C); 3]) -> Result<()>,
) -> Result<()> {
    for segment in outline {
        match *segment {
            Segment::Move(x, y) => {
                let p = point(x, y)?;
                if build {
                    path.move_to(p);
                }
            }
            Segment::Line(x, y) => {
                let p = point(x, y)?;
                if build {
                    path.line_to(p);
                }
            }
            Segment::Curve([x1, y1, x2, y2, x3, y3]) => {
                let points = [point(x1, y1)?, point(x2, y2)?, point(x3, y3)?];
                if build {
                    curve(path, points)?;
                }
            }
            Segment::Close if build => path.close(),
            Segment::Close => {}
        }
        if path.points().len() > max_points {
            return Err(outline_point_limit());
        }
    }
    Ok(())
}

impl Renderer<'_> {
    fn point(&self, x: Fixed, y: Fixed) -> Result<Point> {
        to_device(&self.state.ctm, x, y)
    }

    fn fill(&mut self, path: &Path, paint: Option<Paint>) -> Result<()> {
        self.fill_with(path, FillRule::NonZero, paint)
    }

    /// Reads the pattern of a paint in the check, where nothing is filled,
    /// so that the errors of its content are found (docs/adr/0072).
    fn check_paint(&mut self, paint: Option<Paint>) -> Result<()> {
        match paint {
            Some(Paint::Pattern(fill)) if !self.paint => {
                self.fill_pattern(&Path::new(), FillRule::NonZero, &fill)
            }
            _ => Ok(()),
        }
    }

    /// Whether pixels are painted: the page is rendered, and the content
    /// is not hidden as optional content (docs/adr/0074).
    fn paints(&self) -> bool {
        self.paint && self.hidden_from.is_none()
    }

    /// Whether the content of an `OC` value is visible (docs/adr/0074).
    fn optional_visible(&self, oc: &Object) -> Result<bool> {
        self.doc.optional_content()?.visible(self.doc, oc)
    }

    /// `BDC /OC /name`: opens a section, hidden if the OCG or the OCMD of
    /// `name` in the resources' `Properties` is not visible
    /// (docs/adr/0074). The entry is read in a hidden section as well.
    fn begin_optional(&mut self, name: &[u8]) -> Result<()> {
        let properties = self
            .doc
            .get_dict(&self.resources, "Properties")?
            .unwrap_or_default();
        let entry = properties.get(name).ok_or_else(|| {
            Error::new(format!(
                "no property list {} in the resources",
                content::keyword_name(name)
            ))
        })?;
        let visible = self.optional_visible(entry)?;
        if !visible && self.hidden_from.is_none() {
            self.hidden_from = Some(self.marked_depth);
        }
        self.marked_depth += 1;
        Ok(())
    }

    /// `EMC`: closes a section, and ends the hiding that it began.
    fn end_marked(&mut self) {
        self.marked_depth = self.marked_depth.saturating_sub(1);
        if self.hidden_from == Some(self.marked_depth) {
            self.hidden_from = None;
        }
    }

    /// Runs `f` with the content hidden if `visible` is false, as for a
    /// form or an image whose `OC` is not visible (docs/adr/0074).
    fn within_optional<T>(&mut self, visible: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = (self.marked_depth, self.hidden_from);
        if !visible && self.hidden_from.is_none() {
            self.hidden_from = Some(self.marked_depth);
        }
        let result = f(self);
        (self.marked_depth, self.hidden_from) = saved;
        result
    }

    /// Fills a path under a rule with a color or a pattern (docs/adr/0072),
    /// within the clip if there is one (docs/adr/0027). No color paints
    /// nothing (docs/adr/0065), nor does hidden optional content
    /// (docs/adr/0074).
    fn fill_with(&mut self, path: &Path, rule: FillRule, paint: Option<Paint>) -> Result<()> {
        let rgb = match paint {
            None => return Ok(()),
            Some(Paint::Ink(ink)) => return self.fill_ink(path, rule, &ink),
            Some(Paint::Pattern(_)) if self.separation.is_some() => {
                return Err(separation::unsupported("patterns"));
            }
            Some(Paint::Pattern(fill)) => return self.fill_pattern(path, rule, &fill),
            Some(Paint::Rgb(_)) if self.separation.is_some() => {
                return Err(separation::unsupported("an RGB annotation placeholder"));
            }
            Some(Paint::Rgb(rgb)) => rgb,
        };
        if !self.paints() {
            return Ok(());
        }
        let clip = self.state.clip.map(|i| self.clips.get(i));
        match (&mut self.capture, clip) {
            (Some(capture), clip) => {
                capture.fill(&mut self.canvas, path, rule, rgb, &mut self.scratch, clip)
            }
            (None, None) => self.canvas.fill(path, rule, rgb, &mut self.scratch),
            (None, Some(clip)) => self
                .canvas
                .fill_within(path, rule, rgb, &mut self.scratch, clip),
        }
        Ok(())
    }

    /// Whether the user path is built beside the device path: the CTM
    /// does not keep angles, so a stroke would be built in user space
    /// (docs/adr/0027).
    fn builds_user_path(&self) -> Result<bool> {
        Ok(!keeps_angles(&self.state.ctm)?)
    }

    /// Narrows the clip to the path under the rule (docs/adr/0027): the
    /// new mask goes right after the mask of the state below, whose masks
    /// the state keeps; the masks above it are free.
    fn clip_to(&mut self, path: &Path, rule: FillRule) -> Result<()> {
        // Counted before the masks, so that the check finds it
        // (docs/adr/0030).
        if !self.state.own_clip {
            self.state.clips += 1;
            self.state.own_clip = true;
        }
        if self.state.clips > MAX_CLIPS {
            return Err(Error::new(format!("clips nested deeper than {MAX_CLIPS}")));
        }
        if !self.paint && !self.marking.collecting() {
            return Ok(());
        }
        let keep = self
            .stack
            .last()
            .and_then(|s| s.graphics.clip)
            .map_or(0, |i| i + 1);
        let index = self.clips.intersect(
            keep,
            self.state.clip,
            path,
            rule,
            self.width,
            self.height,
            &mut self.scratch,
        );
        self.state.clip = Some(index);
        Ok(())
    }

    /// The frame of the flattening of a curve of the page's path
    /// (docs/adr/0025): with a dash array, none, since the dashes are
    /// measured along the flattened curve; with a solid line and a CTM
    /// that keeps angles or a hairline, the margin of the stroke; otherwise
    /// the canvas alone, since the stroke uses the user path (docs/adr/0022).
    fn curve_frame(&self) -> Frame {
        if !self.state.dash.is_empty() {
            return Frame::NONE;
        }
        let half = if self.state.line_width == Fixed::ZERO {
            Ok(128)
        } else {
            stroke_half_width(&self.state.ctm, self.state.line_width)
        };
        match half {
            Ok(half) => Frame::around(self.width, self.height, stroke_margin(half)),
            Err(_) => self.frame,
        }
    }

    /// Strokes the page's path (`S`) with the line color, after the checks
    /// that find its errors without drawing (docs/adr/0025): the CTM keeps
    /// angles, the period of the dash array is at least 1/16 pixel, and
    /// the points with the margin of the stroke are within i32.
    fn stroke_path(&mut self, path: &Path) -> Result<()> {
        let scale = stroke_scale(&self.state.ctm)?;
        let half = half_width(self.state.line_width, scale)?;
        let mut dash = std::mem::take(&mut self.dash);
        dash.clear();
        let lengths = self
            .state
            .dash
            .iter()
            .try_for_each(|&v| dash_length(v, scale).map(|l| dash.push(l)));
        let result = lengths.and_then(|()| {
            // An odd array is its double (docs/adr/0025).
            let doubled = if dash.len() % 2 == 1 { 2 } else { 1 };
            let period: i128 = dash.iter().map(|&l| i128::from(l)).sum::<i128>() * doubled;
            if !dash.is_empty() && period < MIN_DASH_PERIOD {
                return Err(Error::new("dash pattern shorter than 1/16 pixel"));
            }
            let phase = if dash.is_empty() {
                0
            } else {
                (i128::from(dash_length(self.state.dash_phase, scale)?) % period) as i64
            };
            let margin = stroke_margin(half);
            let reach = i64::from(i32::MAX) - margin;
            let beyond = |v: i32| i64::from(v).abs() > reach;
            if path.points().iter().any(|&(x, y)| beyond(x) || beyond(y)) {
                return Err(Error::new("stroke outside the range of coordinates"));
            }
            if self.paints() {
                let style = Stroke {
                    half,
                    cap: self.state.cap,
                    join: self.join(),
                    dash: &dash,
                    phase,
                    flatness: crate::raster::FLATNESS,
                };
                let frame = Frame::around(self.width, self.height, margin);
                let mut outline = std::mem::take(&mut self.outline);
                outline.clear();
                stroke_styled_into(path, &style, &frame, &mut self.strokes, &mut outline);
                let paint = self.state.stroke.clone();
                let filled = self.fill(&outline, paint);
                self.outline = outline;
                filled?;
            } else {
                self.check_paint(self.state.stroke.clone())?;
            }
            Ok(())
        });
        self.dash = dash;
        result
    }

    /// The join of the strokes of the state: `j` with the limit `M`
    /// (docs/adr/0027).
    fn join(&self) -> Join {
        match self.state.line_join {
            1 => Join::Round,
            2 => Join::Bevel,
            _ => Join::Miter(self.state.miter_limit.raw()),
        }
    }

    /// Strokes the page's path under a CTM that does not keep angles
    /// (docs/adr/0027): the outline is built in user space, in units of
    /// 2^−32, with the widths and the dashes as they are, and its points
    /// are mapped to the device as the points of a path are. The checks
    /// find the errors without drawing: a dash period too short for the
    /// bound of the scale, and points beyond the device. A hairline uses
    /// the same dash measurements and builds its outline in device space.
    fn stroke_user_path(&mut self) -> Result<()> {
        let ctm = self.state.ctm;
        let bound = scale_bound(&ctm);
        let half = div_round_i64(self.state.line_width.raw(), 2).max(1);
        let mut dash = std::mem::take(&mut self.dash);
        dash.clear();
        dash.extend(self.state.dash.iter().map(|v| v.raw()));
        let result = (|| {
            let doubled = if dash.len() % 2 == 1 { 2 } else { 1 };
            let period: i128 = dash.iter().map(|&l| i128::from(l)).sum::<i128>() * doubled;
            if !dash.is_empty() && !user_period_is_long_enough(period, bound) {
                return Err(Error::new("dash pattern shorter than 1/16 pixel"));
            }
            let phase = if dash.is_empty() {
                0
            } else {
                (i128::from(self.state.dash_phase.raw()) % period) as i64
            };
            let beyond = |v: i64| v.abs() > USER_REACH;
            if self
                .user_path
                .points()
                .iter()
                .any(|&(x, y)| beyond(x) || beyond(y))
            {
                return Err(Error::new("stroke outside the range of coordinates"));
            }
            if self.state.line_width == Fixed::ZERO {
                return self.stroke_affine_hairline(&dash, phase);
            }
            let style = Stroke {
                half,
                cap: self.state.cap,
                join: self.join(),
                dash: &dash,
                phase,
                flatness: user_flatness(bound),
            };
            let mut user_outline = std::mem::take(&mut self.user_outline);
            user_outline.clear();
            stroke_styled_into(
                &self.user_path,
                &style,
                &Frame::NONE,
                &mut self.user_strokes,
                &mut user_outline,
            );
            // The points are mapped without the checks when the bounds
            // show that they fit (docs/adr/0015).
            let extent = user_outline
                .points()
                .iter()
                .fold((0, 0), |(mx, my), &(x, y)| {
                    (mx.max(x.unsigned_abs()), my.max(y.unsigned_abs()))
                });
            let fits = fits_with_extent(&ctm, extent);
            let mut outline = std::mem::take(&mut self.outline);
            outline.clear();
            let mapped = user_outline.subpaths().try_for_each(|s| {
                s.points.iter().enumerate().try_for_each(|(i, &(x, y))| {
                    let (x, y) = (Fixed::from_raw(x), Fixed::from_raw(y));
                    let p = if fits {
                        to_device_fitting(&ctm, x, y)
                    } else {
                        to_device(&ctm, x, y)
                            .map_err(|_| Error::new("stroke outside the range of coordinates"))?
                    };
                    if i == 0 {
                        outline.move_to(p);
                    } else {
                        outline.line_to(p);
                    }
                    Ok::<_, Error>(())
                })?;
                outline.close();
                Ok(())
            });
            let filled = match mapped {
                Ok(()) if self.paints() => self.fill(&outline, self.state.stroke.clone()),
                Ok(()) => self.check_paint(self.state.stroke.clone()),
                Err(e) => Err(e),
            };
            self.outline = outline;
            self.user_outline = user_outline;
            filled
        })();
        self.dash = dash;
        result
    }

    fn stroke_affine_hairline(&mut self, dash: &[i64], phase: i64) -> Result<()> {
        let style = Stroke {
            half: 128,
            cap: self.state.cap,
            join: self.join(),
            dash,
            phase,
            flatness: crate::raster::FLATNESS,
        };
        let margin = stroke_margin(style.half);
        let reach = i64::from(i32::MAX) - margin;
        let ctm = self.state.ctm;
        let map = |(x, y)| {
            to_device(&ctm, Fixed::from_raw(x), Fixed::from_raw(y))
                .ok()
                .filter(|&(x, y)| i64::from(x).abs() <= reach && i64::from(y).abs() <= reach)
                .ok_or_else(|| Error::new("stroke outside the range of coordinates"))
        };
        let frame = Frame::around(self.width, self.height, margin);
        let mut outline = std::mem::take(&mut self.outline);
        outline.clear();
        let result = stroke_mapped_hairline(
            &self.user_path,
            &style,
            &frame,
            &mut self.user_strokes,
            &mut outline,
            map,
        );
        let result = match result {
            Ok(()) if self.paints() => self.fill(&outline, self.state.stroke.clone()),
            Ok(()) => self.check_paint(self.state.stroke.clone()),
            Err(e) => Err(e),
        };
        self.outline = outline;
        result
    }

    /// Strokes the page's path (`S`, `B`, `B*`) in the way of its CTM.
    fn stroke_current_path(&mut self) -> Result<()> {
        if self.builds_user_path()? {
            return self.stroke_user_path();
        }
        let path = std::mem::take(&mut self.path);
        let result = self.stroke_path(&path);
        self.path = path;
        result
    }

    /// Ends the page's path with a painting operator: fills it under the
    /// rule, strokes it, narrows the clip to it if a `W` or `W*` came
    /// before, and empties it (docs/adr/0027).
    fn end_path(&mut self, fill: Option<FillRule>, stroke: bool) -> Result<()> {
        let mut path = std::mem::take(&mut self.path);
        let filled = match fill {
            Some(rule) => {
                let paint = self.state.fill.clone();
                self.painting(false, |r| r.fill_with(&path, rule, paint))
            }
            None => Ok(()),
        };
        self.path = std::mem::take(&mut path);
        filled?;
        let stroked = if stroke {
            self.painting(true, Self::stroke_current_path)
        } else {
            Ok(())
        };
        let stroked = match self.pending_clip.take() {
            Some(rule) if stroked.is_ok() => {
                let path = std::mem::take(&mut self.path);
                let clipped = self.clip_to(&path, rule);
                self.path = path;
                clipped
            }
            _ => stroked,
        };
        self.path.clear();
        self.user_path.clear();
        stroked
    }

    /// The font of a name of the resources, read at its first use.
    fn font(&mut self, name: &[u8]) -> Result<Arc<Font>> {
        if let Some(f) = self.fonts.get(name) {
            return Ok(f.clone());
        }
        let fonts = self
            .doc
            .get_dict(&self.resources, "Font")?
            .unwrap_or_default();
        let obj = fonts
            .get(name)
            .ok_or_else(|| Error::new("no such font in the resources"))?;
        let font = self.cache.get(self.doc, obj)?;
        self.note_substitution(&font);
        self.fonts.insert(name.to_vec(), font.clone());
        Ok(font)
    }

    /// Keeps the warning of a font drawn with a substitute (docs/adr/0067).
    fn note_substitution(&mut self, font: &Font) {
        if let Some(warning) = font.substitution() {
            self.substitutions
                .push((self.op_number, warning.to_string()));
            self.note_system_font(warning);
        }
    }

    /// Whether the separations are for the plates of a RIP job.
    fn in_production(&self) -> bool {
        self.separation
            .as_ref()
            .is_some_and(Separation::in_production)
    }

    /// What is wrong on the separations with a code of a font that is not
    /// embedded: `text` is the Unicode of the code, empty if it is not known,
    /// and `drawing` how the substitutes draw it. Invisible text is exempt.
    /// The plates of a RIP job take no other code of such a font, hidden or
    /// blank (docs/adr/0140); other separations let these pass
    /// (docs/adr/0138).
    fn unembedded_glyph(&self, text: &[u32], drawing: Drawing) -> Option<GlyphFault> {
        if self.separation.is_none() || self.state.render_mode == 3 {
            return None;
        }
        let production = self.in_production();
        if !production && !self.paints() {
            return None;
        }
        match drawing {
            Drawing::NoGlyph if !is_blank_text(text) => Some(GlyphFault::Missing),
            Drawing::Outline => Some(GlyphFault::Substituted),
            Drawing::NoGlyph | Drawing::EmptyOutline => {
                production.then_some(GlyphFault::Substituted)
            }
        }
    }

    /// Stops the plates of a RIP job at a fault of a glyph (docs/adr/0139,
    /// 0140); other separations keep, once on the page, the warning of a
    /// missing glyph (docs/adr/0138). `raw` is the code.
    fn report_glyph(
        &mut self,
        base_font: &str,
        raw: (usize, u32),
        fault: GlyphFault,
    ) -> Result<()> {
        if self.in_production() {
            let code = format!("{:0digits$X}", raw.1, digits = 2 * raw.0);
            return Err(Error::new(match fault {
                GlyphFault::Notdef => {
                    format!("code <{code}> of {base_font} selects the .notdef glyph")
                }
                GlyphFault::Missing => {
                    format!("no glyph for code <{code}> of {base_font}, which is not embedded")
                }
                GlyphFault::Substituted => format!("font program not embedded: {base_font}"),
            }));
        }
        if fault == GlyphFault::Missing {
            let warning = missing_glyph_warning(base_font);
            if !self.substitutions.iter().any(|(_, w)| *w == warning) {
                self.substitutions.push((self.op_number, warning));
            }
        }
        Ok(())
    }

    /// Keeps, after the warning of a system font, the warning that the
    /// output depends on the system fonts, once (docs/adr/0078).
    fn note_system_font(&mut self, warning: &str) {
        if is_system_warning(warning)
            && !self
                .substitutions
                .iter()
                .any(|(_, w)| w == SYSTEM_FONT_DEPENDENCE)
        {
            self.substitutions
                .push((self.op_number, SYSTEM_FONT_DEPENDENCE.to_string()));
        }
    }

    /// Sets the entries of a graphics state dictionary of the resources
    /// (docs/adr/0064).
    fn ext_gstate(&mut self, name: &[u8]) -> Result<()> {
        let missing = || Error::new(format!("no ExtGState {}", String::from_utf8_lossy(name)));
        let states = self
            .doc
            .get_dict(&self.resources, "ExtGState")?
            .unwrap_or_default();
        let dict = match self.doc.resolve(states.get(name).ok_or_else(missing)?)? {
            Object::Dict(dict) => dict,
            Object::Null => return Err(missing()),
            other => {
                return Err(Error::new(format!(
                    "ExtGState {} is not a dictionary: {}",
                    String::from_utf8_lossy(name),
                    other.describe()
                )));
            }
        };
        self.apply_ext_gstate(&dict)
    }

    /// Sets the entries of a graphics state dictionary (docs/adr/0064).
    fn apply_ext_gstate(&mut self, dict: &Dict) -> Result<()> {
        let settings = ext_gstate::settings(self.doc, dict)?;
        if self.separation.is_some() {
            let overprint = &mut self.state.overprint;
            if let Some(Object::Bool(value)) = self.doc.get(dict, "OP")? {
                overprint.stroke = value;
                overprint.fill = value;
            }
            if let Some(Object::Bool(value)) = self.doc.get(dict, "op")? {
                overprint.fill = value;
            }
            match self.doc.get(dict, "OPM")? {
                Some(Object::Int(0)) => overprint.nonzero = false,
                Some(Object::Int(1)) => overprint.nonzero = true,
                Some(_) => {
                    return Err(separation::unsupported(
                        "an overprint mode other than 0 or 1",
                    ));
                }
                None => {}
            }
            if matches!(settings.transparency.soft_mask, Some(Some(_))) && self.paints() {
                return Err(separation::unsupported("a graphics-state soft mask"));
            }
        }
        settings.ops.iter().try_for_each(|op| self.op(op))?;
        if let Some(on) = settings.black_point {
            self.state.rendering.black_point = on;
            self.convert_colors_again()?;
        }
        if let Some((font, size)) = settings.font {
            let font = self.cache.get(self.doc, &Object::Ref(font))?;
            self.note_substitution(&font);
            self.state.font = Some(font);
            self.state.font_size = size;
        }
        let transparency = settings.transparency;
        let alpha = crate::transparency::from_fixed;
        if let Some(a) = transparency.stroke_alpha {
            self.state.stroke_alpha = alpha(a);
        }
        if let Some(a) = transparency.fill_alpha {
            self.state.fill_alpha = alpha(a);
        }
        if let Some(mode) = transparency.blend {
            self.state.blend = mode;
        }
        if let Some(shape) = transparency.alpha_is_shape {
            self.state.alpha_is_shape = shape;
        }
        if let Some(knockout) = transparency.knockout_text {
            self.state.knockout_text = knockout;
        }
        match transparency.soft_mask {
            None => {}
            Some(None) => self.state.soft_mask = None,
            Some(Some(dict)) => self.state.soft_mask = self.soft_mask(&dict)?,
        }
        Ok(())
    }

    fn text_matrices(&mut self) -> &mut TextMatrices {
        self.text
            .as_mut()
            .expect("the parser checked the text object")
    }

    fn move_text_line(&mut self, x: Fixed, y: Fixed) -> Result<()> {
        let text = self.text_matrices();
        *text = TextMatrices::new(Matrix::translation(x, y).concat(&text.line)?);
        Ok(())
    }

    fn next_text_line(&mut self) -> Result<()> {
        self.move_text_line(Fixed::ZERO, self.state.leading.checked_neg()?)
    }

    fn advance_text(&mut self, vertical: bool, advance: Fixed) -> Result<()> {
        let shift = if vertical {
            Matrix::translation(Fixed::ZERO, advance)
        } else {
            Matrix::translation(advance.checked_mul(self.state.h_scale)?, Fixed::ZERO)
        };
        let text = self.text_matrices();
        text.position = shift.concat(&text.position)?;
        Ok(())
    }

    fn text_font(&self, operator: &str) -> Result<Arc<Font>> {
        self.state
            .font
            .clone()
            .ok_or_else(|| Error::new(format!("{operator} without a font")))
    }

    fn show_text(&mut self, s: &Text) -> Result<()> {
        let font = self.text_font("Tj")?;
        self.show_text_with_font(s, &font)
    }

    fn show_text_with_font(&mut self, s: &Text, font: &Font) -> Result<()> {
        font.for_each_character(s.bytes(), |cid, word_space, raw| {
            self.show_glyph(font, cid, word_space, raw)
        })
    }

    fn show_text_array(&mut self, items: &[TextItem<'_>]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let font = self.text_font("TJ")?;
        for item in items {
            match item {
                TextItem::Text(s) => self.show_text_with_font(s, &font)?,
                TextItem::Adjustment(value) => {
                    let advance = thousandth(*value)?
                        .checked_mul(self.state.font_size)?
                        .checked_neg()?;
                    self.advance_text(font.is_vertical(), advance)?;
                }
            }
        }
        Ok(())
    }

    /// Shows a glyph of a Type3 font: its procedure under the CTM times
    /// the text rendering matrix and the `FontMatrix`, within `q` and `Q`,
    /// unless the mode is 3 or 7; the procedure adds nothing to the clip.
    /// The advance is the width of `Widths` mapped by the `FontMatrix`
    /// (docs/adr/0075).
    fn show_type3_glyph(
        &mut self,
        font: &Font,
        type3: &Type3,
        code: u16,
        word_space: bool,
    ) -> Result<()> {
        let size = self.state.font_size;
        let mut advance = font
            .width(code)
            .checked_mul(type3.matrix().a)?
            .checked_mul(size)?
            .checked_add(self.state.character_spacing)?;
        if word_space {
            advance = advance.checked_add(self.state.word_spacing)?;
        }
        if self.measure.is_some() {
            // Measured as a glyph that is not drawn by Unicode
            // (docs/adr/0077).
            let scale = Matrix::new([
                size.checked_mul(self.state.h_scale)?,
                Fixed::ZERO,
                Fixed::ZERO,
                size,
                Fixed::ZERO,
                self.state.rise,
            ]);
            let text_to_device = scale
                .concat(&self.text_matrices().position)?
                .concat(&self.state.ctm)?;
            let width = font.width(code).checked_mul(type3.matrix().a)?;
            let point = |(x, y): (Fixed, Fixed)| {
                (
                    text_context::sixty_fourths(x),
                    text_context::sixty_fourths(y),
                )
            };
            self.record_glyph(text_context::Glyph {
                origin: point(text_to_device.apply(Fixed::ZERO, Fixed::ZERO)?),
                end: point(text_to_device.apply(width, Fixed::ZERO)?),
                x_axis: point(text_to_device.apply_vector(Fixed::ONE, Fixed::ZERO)?),
                y_axis: point(text_to_device.apply_vector(Fixed::ZERO, Fixed::ONE)?),
                text: None,
            })?;
            return self.advance_text(false, advance);
        }
        if self.state.render_mode % 4 != 3
            && let Some(procedure) = type3.procedure(self.doc, code)?
        {
            let scale = Matrix::new([
                size.checked_mul(self.state.h_scale)?,
                Fixed::ZERO,
                Fixed::ZERO,
                size,
                Fixed::ZERO,
                self.state.rise,
            ]);
            let text_to_user = scale.concat(&self.text_matrices().position)?;
            let ctm = type3
                .matrix()
                .concat(&text_to_user.concat(&self.state.ctm)?)?;
            self.glyph_procedure(&procedure, ctm, type3.resources())?;
        }
        self.advance_text(false, advance)
    }

    /// Runs the procedure of a Type3 glyph as content outside a text
    /// object, under `ctm`, with the resources of the font or else of the
    /// content, within `q` and `Q` (docs/adr/0075).
    fn glyph_procedure(
        &mut self,
        procedure: &GlyphProcedure,
        ctm: Matrix,
        resources: Option<&Dict>,
    ) -> Result<()> {
        if self.type3_depth >= MAX_TYPE3_DEPTH {
            return Err(Error::new("Type3 fonts nested too deeply"));
        }
        content::check_resources(
            self.doc,
            resources.unwrap_or(&*self.resources),
            &procedure.ops,
        )?;
        // q
        self.save()?;
        let depth = self.stack.len();
        let text_clip = std::mem::take(&mut self.text_clip);
        let uncolored = self.uncolored;
        self.text = None;
        self.state.ctm = ctm;
        let pattern_base = std::mem::replace(&mut self.pattern_base, ctm);
        self.uncolored |= procedure.kind == GlyphKind::Uncolored;
        self.type3_depth += 1;
        let own = resources.map(|resources| {
            (
                std::mem::replace(&mut self.resources, Cow::Owned(resources.clone())),
                std::mem::take(&mut self.fonts),
            )
        });
        let drawn = self.run_ops(&procedure.ops);
        if let Some((resources, fonts)) = own {
            self.resources = resources;
            self.fonts = fonts;
        }
        self.type3_depth -= 1;
        self.uncolored = uncolored;
        self.pattern_base = pattern_base;
        // Q, whatever the procedure left on the stack
        self.stack.truncate(depth);
        let saved = self.stack.pop().expect("the state saved before the glyph");
        self.state = saved.graphics;
        self.text = saved.text;
        self.text_clip = text_clip;
        self.path.clear();
        self.user_path.clear();
        self.pending_clip = None;
        self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
        drawn
    }

    fn show_glyph(
        &mut self,
        font: &Font,
        cid: u16,
        word_space: bool,
        raw: (usize, u32),
    ) -> Result<()> {
        let serial = self.glyph_serial;
        self.glyph_serial += 1;
        if let Some(type3) = font.type3() {
            return self.show_type3_glyph(font, type3, cid, word_space);
        }
        let size = self.state.font_size;
        let scale = Matrix::new([
            size.checked_mul(self.state.h_scale)?,
            Fixed::ZERO,
            Fixed::ZERO,
            size,
            Fixed::ZERO,
            self.state.rise,
        ]);
        let text_to_user = scale.concat(&self.text_matrices().position)?;
        let text_to_device = text_to_user.concat(&self.state.ctm)?;
        // In vertical writing, the glyph is placed back by its position vector (9.7.4.3).
        let vertical = font.is_vertical();
        let (shift, width) = if vertical {
            let (w1, vx, vy) = font.vertical_metrics(cid)?;
            let shift = Matrix::translation(
                thousandth(vx)?.checked_neg()?,
                thousandth(vy)?.checked_neg()?,
            );
            (shift, w1)
        } else {
            (Matrix::IDENTITY, font.width(cid))
        };
        let mut advance = thousandth(width)?
            .checked_mul(size)?
            .checked_add(self.state.character_spacing)?;
        if word_space {
            advance = advance.checked_add(self.state.word_spacing)?;
        }
        let unicode = font.unicode_text(cid, raw)?;
        if self.measure.is_some() {
            let origin = text_to_device.apply(Fixed::ZERO, Fixed::ZERO)?;
            let end = text_to_device.apply(thousandth(font.width(cid))?, Fixed::ZERO)?;
            let x_axis = text_to_device.apply_vector(Fixed::ONE, Fixed::ZERO)?;
            let y_axis = text_to_device.apply_vector(Fixed::ZERO, Fixed::ONE)?;
            let point = |(x, y): (Fixed, Fixed)| {
                (
                    text_context::sixty_fourths(x),
                    text_context::sixty_fourths(y),
                )
            };
            self.record_glyph(text_context::Glyph {
                origin: point(origin),
                end: point(end),
                x_axis: point(x_axis),
                y_axis: point(y_axis),
                text: unicode,
            })?;
            return self.advance_text(vertical, advance);
        }
        match unicode {
            None => {
                if self.separation.is_some()
                    && let Some(base_font) = font.notdef(cid)?
                {
                    self.report_glyph(base_font, raw, GlyphFault::Notdef)?;
                }
                let (outline, extent) = font.outline_and_extent(cid, &mut self.segments)?;
                if let Some(base_font) = font.unembedded() {
                    let drawing = if font.lacks_glyph(cid)? {
                        Drawing::NoGlyph
                    } else {
                        Drawing::of([&*outline])
                    };
                    if let Some(fault) = self.unembedded_glyph(&[], drawing) {
                        self.report_glyph(base_font, raw, fault)?;
                    }
                }
                let glyph_to_text = font.glyph_matrix()?.concat(&shift)?;
                self.draw_glyph_outline(
                    &outline,
                    extent,
                    &glyph_to_text,
                    &text_to_user,
                    &text_to_device,
                )?;
            }
            Some(text) => {
                // The plan that the neighbours made, else the text alone
                // (docs/adr/0077).
                let plan = self
                    .glyph_plans
                    .get(serial)
                    .cloned()
                    .flatten()
                    .filter(|plan| {
                        plan.text.get(plan.added.0..plan.text.len() - plan.added.1)
                            == Some(text.as_slice())
                    })
                    .unwrap_or_else(|| GlyphPlan::alone(&text));
                let (pieces, warning) = font.unicode_pieces(&plan)?;
                #[cfg(test)]
                let warning_name = warning.clone().unwrap_or_default();
                if let Some(warning) = warning
                    && !self.substitutions.iter().any(|(_, w)| *w == warning)
                {
                    self.substitutions.push((self.op_number, warning.clone()));
                    self.note_system_font(&warning);
                }
                if let Some(base_font) = font.unembedded() {
                    let drawing = Drawing::of(pieces.iter().map(|piece| &*piece.outline.0));
                    if let Some(fault) = self.unembedded_glyph(&text, drawing) {
                        self.report_glyph(base_font, raw, fault)?;
                    }
                }
                for piece in pieces {
                    let glyph_to_text = piece.matrix.concat(&shift)?;
                    #[cfg(test)]
                    drawn::record(
                        &warning_name,
                        piece.gid,
                        glyph_to_text.concat(&text_to_device)?,
                    );
                    let (outline, extent) = piece.outline;
                    self.draw_glyph_outline(
                        &outline,
                        extent,
                        &glyph_to_text,
                        &text_to_user,
                        &text_to_device,
                    )?;
                }
            }
        }
        self.advance_text(vertical, advance)
    }

    /// Draws an outline of a glyph under the matrices of the glyph: fills,
    /// strokes or adds it to the clip by the text rendering mode.
    fn draw_glyph_outline(
        &mut self,
        outline: &[Segment],
        extent: (u64, u64),
        glyph_to_text: &Matrix,
        text_to_user: &Matrix,
        text_to_device: &Matrix,
    ) -> Result<()> {
        let glyph_to_device = glyph_to_text.concat(text_to_device)?;
        let clipping = self.state.render_mode >= 4;
        let base_mode = self.state.render_mode % 4;
        let fill = base_mode == 0 || base_mode == 2;
        let stroke = base_mode == 1 || base_mode == 2;
        let affine = stroke && self.builds_user_path()?;
        let draw_outline = clipping || stroke && !affine || self.paints() && fill;
        let frame = if stroke {
            self.curve_frame()
        } else {
            self.frame
        };
        let flatness = self.state.path_flatness.raw() >> 24;
        let max_points = if clipping {
            MAX_TEXT_CLIP_POINTS - self.text_clip.points().len()
        } else {
            usize::MAX
        };
        let bounds = affine_bounds(&glyph_to_device, extent);
        let fits = bounds_within(bounds, i64::from(i32::MAX));
        // Check the controls as well as the flattened points under the
        // stroke's coordinate margin, as for the original mode 2.
        let half =
            (stroke && !affine).then(|| stroke_half_width(&self.state.ctm, self.state.line_width));
        let reach = i64::from(i32::MAX) - half.and_then(Result::ok).map_or(0, stroke_margin);
        let within = !stroke || affine || bounds_within(bounds, reach);
        let mut path = std::mem::take(&mut self.glyph);
        path.clear();
        // The plates of a RIP job paint even a contour of no area, which a
        // font does not mean to show: only its strokes do (docs/adr/0153).
        let solid = match self.scratch.scan() {
            Scan::Centers => with_area(outline),
            Scan::Coverage => None,
        };
        let result = (|| {
            if draw_outline && fits && within && !clipping {
                trace_outline_fitting(outline, &mut path, &glyph_to_device, &frame, flatness);
            } else if draw_outline || !fits || !within {
                let point = |x, y| {
                    let p = if fits {
                        to_device_fitting(&glyph_to_device, x, y)
                    } else {
                        to_device(&glyph_to_device, x, y)?
                    };
                    if !within && (i64::from(p.0).abs() > reach || i64::from(p.1).abs() > reach) {
                        return Err(Error::new("glyph stroke outside the range of coordinates"));
                    }
                    Ok(p)
                };
                trace_outline(
                    outline,
                    &mut path,
                    draw_outline,
                    point,
                    max_points,
                    |path, points| {
                        if path.curve_to_flat_limited(points, &frame, flatness, max_points) {
                            Ok(())
                        } else {
                            Err(outline_point_limit())
                        }
                    },
                )?;
            }
            if affine {
                let matrix = glyph_to_text.concat(text_to_user)?;
                let bound = scale_bound(&self.state.ctm);
                let tolerance = (((self.state.path_flatness.raw() as u128) << 32) / bound)
                    .min(i64::MAX as u128) as i64;
                self.user_path.clear();
                trace_outline(
                    outline,
                    &mut self.user_path,
                    true,
                    |x, y| {
                        let (x, y) = matrix.apply(x, y)?;
                        let (x, y) = Self::user_point(x, y);
                        if x.unsigned_abs().max(y.unsigned_abs()) > USER_REACH as u64 {
                            return Err(Error::new(
                                "glyph stroke outside the range of coordinates",
                            ));
                        }
                        Ok((x, y))
                    },
                    usize::MAX,
                    |path, [c1, c2, p]| {
                        path.curve_to_flat(c1, c2, p, tolerance);
                        Ok(())
                    },
                )?;
            }

            // The outline has passed the checks above, and this is a part of it.
            let solid = solid.map(|solid| {
                let mut path = Path::new();
                // An empty clip is no clip, and an open point hides all.
                if solid.is_empty() {
                    path.move_to((0, 0));
                }
                trace_outline_fitting(&solid, &mut path, &glyph_to_device, &frame, flatness);
                path
            });
            let inside = solid.as_ref().unwrap_or(&path);
            if clipping && self.hidden_from.is_none() {
                self.text_clip.append(inside);
            }
            if fill {
                let paint = self.state.fill.clone();
                self.painting(false, |r| r.fill(inside, paint))?;
            }
            if stroke {
                let stroked = self.painting(true, |r| {
                    if affine {
                        r.stroke_user_path()
                    } else {
                        r.stroke_path(&path)
                    }
                });
                stroked.map_err(|e| {
                    if e.message() == "stroke outside the range of coordinates" {
                        Error::new("glyph stroke outside the range of coordinates")
                    } else {
                        e
                    }
                })?;
            }
            Ok(())
        })();
        self.glyph = path;
        if affine {
            self.user_path.clear();
        }
        result
    }

    fn check_text_mode(&self, next: i64) -> Result<()> {
        if self.text.is_some() && self.state.render_mode >= 4 && next < 4 {
            return Err(Error::new(
                "leaving a clipping text rendering mode before ET",
            ));
        }
        Ok(())
    }

    fn finish_text(&mut self) -> Result<()> {
        self.flush_pending();
        self.text = None;
        let clip = std::mem::take(&mut self.text_clip);
        let result = if clip.is_empty() {
            Ok(())
        } else {
            self.clip_to(&clip, FillRule::NonZero)
        };
        self.text_clip = clip;
        self.text_clip.clear();
        result
    }

    fn xobject(&mut self, name: &[u8]) -> Result<()> {
        // The entry is a reference, cloned without an allocation; the
        // dictionary of the resources is borrowed when it is direct, so
        // that placing an image allocates nothing (docs/adr/0013).
        let entry = match self.resources.get(b"XObject".as_slice()) {
            Some(Object::Dict(d)) => d.get(name).cloned(),
            _ => self
                .doc
                .get_dict(&self.resources, "XObject")?
                .unwrap_or_default()
                .get(name)
                .cloned(),
        };
        let entry = entry.ok_or_else(|| Error::new("no such XObject in the resources"))?;
        let num = match &entry {
            Object::Ref(r) if self.doc.has_reference(*r) => Some(r.num),
            Object::Ref(r) => return Err(Error::new("an XObject is not a stream").at_object(r.num)),
            _ => None,
        };
        // In a `d1` glyph, an image is read to see whether it is a
        // stencil mask (docs/adr/0075).
        let cached = num
            .filter(|_| !self.uncolored && self.separation.is_none())
            .and_then(|n| self.pictures.cached(self.picture_key(n)));
        let placed = match cached {
            Some(picture) => self.place(&picture),
            None => self.load_xobject(num, &entry),
        };
        placed.map_err(|e| match num {
            Some(n) => e.at_object(n),
            None => e,
        })
    }

    /// The key of the decoded image of object `num` under the rendering of
    /// the state (docs/adr/0066).
    fn picture_key(&self, num: u32) -> PictureKey {
        PictureKey {
            num,
            rendering: self.state.rendering,
        }
    }

    /// Reads the XObject of `entry` and draws it.
    fn load_xobject(&mut self, num: Option<u32>, entry: &Object) -> Result<()> {
        let stream = match self.doc.resolve(entry)? {
            Object::Stream(s) => s,
            _ => return Err(Error::new("an XObject is not a stream")),
        };
        match self
            .doc
            .get(&stream.dict, "Subtype")?
            .as_ref()
            .and_then(Object::as_name)
        {
            Some(b"Image") => {
                // A `d1` glyph draws only stencil masks (docs/adr/0075).
                if self.uncolored || self.separation.is_some() {
                    let stencil =
                        self.doc.get(&stream.dict, "ImageMask")? == Some(Object::Bool(true));
                    if self.uncolored && !stencil {
                        return Ok(());
                    }
                    if self.separation.is_some() && !stencil {
                        return self.sampled_image(&stream);
                    }
                }
                let (doc, rendering) = (self.doc, self.state.rendering);
                let load = || picture::load_with(doc, &stream, rendering);
                let picture = match num {
                    Some(n) => self.pictures.get(self.picture_key(n), load)?,
                    None => Arc::new(load()?),
                };
                self.place(&picture)
            }
            Some(b"Form") => self.form(&stream, num),
            Some(b"PS") => Ok(()),
            _ => {
                let subtype = self
                    .doc
                    .get(&stream.dict, "Subtype")?
                    .map_or("none".into(), |o| o.describe());
                Err(Error::new(format!("unsupported XObject Subtype {subtype}")))
            }
        }
    }

    /// The path of the rectangle `[x0 y0 x1 y1]` under the CTM, in the
    /// buffer of the quadrilateral, and its corners.
    fn quad_of(&mut self, [x0, y0, x1, y1]: [Fixed; 4]) -> Result<[Point; 4]> {
        let corners = [
            self.point(x0, y0)?,
            self.point(x1, y0)?,
            self.point(x1, y1)?,
            self.point(x0, y1)?,
        ];
        self.quad.clear();
        self.quad.move_to(corners[0]);
        corners[1..].iter().for_each(|&c| self.quad.line_to(c));
        self.quad.close();
        Ok(corners)
    }

    fn clip_rectangle(&mut self, bounds: [Fixed; 4]) -> Result<()> {
        self.quad_of(bounds)?;
        let quad = std::mem::take(&mut self.quad);
        let clipped = self.clip_to(&quad, FillRule::NonZero);
        self.quad = quad;
        clipped
    }

    /// Draws the annotations over the content in `Annots` order: the
    /// placeholders of the dynamic annotations (docs/adr/0042) and the
    /// normal appearances of the others (docs/adr/0076), each in the
    /// initial page coordinate system. The marks of `--on-unsupported mark`
    /// do not cover them.
    fn draw_annotations(&mut self, page: &Page, ctm: Matrix) -> Result<()> {
        if page.annotations.is_empty() {
            return Ok(());
        }
        let marking = std::mem::take(&mut self.marking);
        let result = page
            .annotations
            .iter()
            .try_for_each(|annotation| match annotation {
                Annotation::Dynamic(bounds) => self.draw_dynamic_annotation(page, ctm, *bounds),
                Annotation::Appearance { rect, dict } => {
                    self.draw_appearance(page, ctm, *rect, dict)
                }
            });
        self.marking = marking;
        result
    }

    /// Draws the normal appearance of an annotation: its form under the
    /// matrix that fits the box of its `BBox` under its `Matrix` to the
    /// `Rect`, on the initial CTM of the page, from the initial graphics
    /// state (ISO 32000-2 12.5.5, docs/adr/0076). An annotation whose `OC`
    /// is not visible, or whose box has no width or no height, draws
    /// nothing.
    fn draw_appearance(
        &mut self,
        page: &Page,
        ctm: Matrix,
        rect: [Fixed; 4],
        annotation: &Dict,
    ) -> Result<()> {
        if let Some(oc) = annotation.get(b"OC".as_slice())
            && !self.optional_visible(oc)?
        {
            return Ok(());
        }
        let Some((stream, number)) = self.doc.normal_appearance(annotation)? else {
            return Ok(());
        };
        let (bbox, matrix) = self.form_geometry(&stream.dict)?;
        let Some(placement) = appearance_placement(bbox, &matrix, rect)? else {
            return Ok(());
        };
        // The appearance starts from the initial graphics state, outside
        // whatever the content left open, which is kept for the next
        // annotation.
        let state = if self.separation.is_some() {
            GraphicsState::separation(ctm)?
        } else {
            GraphicsState::initial(ctm)?
        };
        let state = std::mem::replace(&mut self.state, state);
        let stack = std::mem::take(&mut self.stack);
        let text = self.text.take();
        let marked = (self.marked_depth, self.hidden_from);
        (self.marked_depth, self.hidden_from) = (0, None);
        self.clips.clear();
        let result = (|| {
            if page.rendering_box != page.media_box {
                self.clip_rectangle(page.rendering_box)?;
            }
            self.state.ctm = placement.concat(&ctm)?;
            self.form(&stream, number)
        })();
        self.clips.clear();
        self.state = GraphicsState {
            clip: None,
            clips: 0,
            own_clip: false,
            ..state
        };
        self.stack = stack;
        self.text = text;
        (self.marked_depth, self.hidden_from) = marked;
        result
    }

    /// Gives a visible dynamic annotation a gray box and a device-space
    /// cross, in the initial page coordinate system (docs/adr/0042).
    fn draw_dynamic_annotation(
        &mut self,
        page: &Page,
        ctm: Matrix,
        bounds: [Fixed; 4],
    ) -> Result<()> {
        self.state.ctm = ctm;
        self.state.clips = 0;
        self.state.own_clip = false;
        self.clips.clear();

        const HALF: i64 = 128;
        let reach = i64::from(i32::MAX) - stroke_margin(HALF);
        let [px0, py0, px1, py1] = page.rendering_box;
        let [x0, y0, x1, y1] = bounds;
        let clipped = [x0.max(px0), y0.max(py0), x1.min(px1), y1.min(py1)];
        if clipped[0] >= clipped[2] || clipped[1] >= clipped[3] {
            return Ok(());
        }
        let corners = self.quad_of(bounds)?;
        if corners
            .iter()
            .any(|&(x, y)| i64::from(x).abs().max(i64::from(y).abs()) > reach)
        {
            return Err(Error::overflow());
        }
        if !self.paint {
            return Ok(());
        }

        // Clip the rectangle in page space before rasterizing its
        // background, without moving the ends of the two diagonals.
        self.state.clip = None;
        self.quad_of(clipped)?;
        let quad = std::mem::take(&mut self.quad);
        let filled = self.fill(&quad, Some(Paint::Rgb([224; 3])));
        let clip = self.clip_to(&quad, FillRule::NonZero);
        self.quad = quad;
        filled?;
        clip?;

        self.path.clear();
        self.path.move_to(corners[0]);
        self.path.line_to(corners[2]);
        self.path.move_to(corners[1]);
        self.path.line_to(corners[3]);
        let mut outline = std::mem::take(&mut self.outline);
        outline.clear();
        stroke_into(&self.path, HALF, &mut outline);
        let filled = self.fill(&outline, Some(Paint::Rgb([96; 3])));
        self.outline = outline;
        filled
    }

    /// Draws a decoded image: the unit square of image space under the
    /// CTM (ISO 32000-1 8.9.4), filled with the interpolated samples
    /// (docs/adr/0027). A singular CTM draws nothing, nor does an image
    /// whose `OC` is not visible (docs/adr/0074).
    fn place(&mut self, picture: &Picture) -> Result<()> {
        let visible = match &picture.optional {
            Some(oc) => self.optional_visible(oc)?,
            None => true,
        };
        let corners = self.quad_of([Fixed::ZERO, Fixed::ZERO, Fixed::ONE, Fixed::ONE])?;
        if signed_area(&corners) == 0 {
            return Ok(());
        }
        let mask = picture
            .mask
            .as_ref()
            .filter(|_| !picture.stencil)
            .map(|m| (m.width, m.height));
        let Some(mapping) = Mapping::new(&self.state.ctm, picture.width, picture.height, mask)?
        else {
            return Ok(());
        };
        if picture.stencil {
            return self.within_optional(visible, |r| r.place_stencil(picture, &mapping));
        }
        if !self.paints() || !visible {
            return Ok(());
        }
        if self.separation.is_some() {
            return Err(separation::unsupported("sampled images"));
        }
        let quad = std::mem::take(&mut self.quad);
        let drawn = self.painting(false, |r| {
            let clip = r.state.clip.map(|i| r.clips.get(i));
            picture::draw(
                &mut r.canvas,
                r.capture.as_mut(),
                &quad,
                &mapping,
                picture,
                clip,
                &mut r.scratch,
            );
            Ok(())
        });
        self.quad = quad;
        drawn
    }

    /// Draws an inline image as the image XObject of its dictionary and
    /// data, with a color space of the resources by its name; it is not
    /// kept in the cache of images (docs/adr/0068). A `d1` glyph draws
    /// only stencil masks (docs/adr/0075).
    fn inline_image(&mut self, image: &content::InlineImage) -> Result<()> {
        let stencil = image.dict.get(b"ImageMask".as_slice()) == Some(&Object::Bool(true));
        if self.uncolored && !stencil {
            return Ok(());
        }
        let mut dict = image.dict.clone();
        if let Some(Object::Name(name)) = dict.get(b"ColorSpace".as_slice())
            && Device::from_name(name).is_none()
        {
            let space = self
                .doc
                .get_dict(&self.resources, "ColorSpace")?
                .and_then(|spaces| spaces.get(name.as_slice()).cloned())
                .ok_or_else(|| {
                    Error::new(format!(
                        "no color space {} in the resources",
                        content::keyword_name(name)
                    ))
                })?;
            dict.insert(b"ColorSpace".to_vec(), space);
        }
        let stream = Stream {
            dict,
            data: image.data.to_vec(),
        };
        if self.separation.is_some() && !stencil {
            return self.sampled_image(&stream);
        }
        let picture = picture::load_with(self.doc, &stream, self.state.rendering)?;
        self.place(&picture)
    }

    /// Paints a stencil mask in the fill color (docs/adr/0068): the
    /// coverage of the image's parallelogram, times the opacity of the
    /// mask at each pixel, becomes the clip of a fill of the pixels it
    /// covers, within a saved state. The check reads the paint.
    fn place_stencil(&mut self, picture: &Picture, mapping: &Mapping) -> Result<()> {
        let paint = self.state.fill.clone();
        if !self.paints() {
            return self.check_paint(paint);
        }
        self.save()?;
        let result = self.fill_stencil(picture, mapping, paint);
        let saved = self
            .stack
            .pop()
            .expect("the state saved for the stencil mask");
        self.state = saved.graphics;
        self.text = saved.text;
        self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
        result
    }

    fn fill_stencil(
        &mut self,
        picture: &Picture,
        mapping: &Mapping,
        paint: Option<Paint>,
    ) -> Result<()> {
        let quad = std::mem::take(&mut self.quad);
        let clipped = self.clip_to(&quad, FillRule::NonZero);
        self.quad = quad;
        clipped?;
        let Some(index) = self.state.clip else {
            return Ok(());
        };
        self.clips
            .get_mut(index)
            .modulate(|y, x0, values| picture::stencil_row(mapping, picture, y, x0, values));
        let Some((x0, y0, x1, y1)) = self.clips.get(index).bounds() else {
            return Ok(());
        };
        let one = crate::raster::ONE;
        let at = |x: usize, y: usize| (x as i32 * one, y as i32 * one);
        let mut rect = Path::new();
        rect.move_to(at(x0, y0));
        rect.line_to(at(x1, y0));
        rect.line_to(at(x1, y1));
        rect.line_to(at(x0, y1));
        rect.close();
        self.painting(false, |r| r.fill_with(&rect, FillRule::NonZero, paint))
    }

    /// The `BBox` of a form and its `Matrix` (ISO 32000-1 8.10.1).
    fn form_geometry(&self, dict: &Dict) -> Result<([Fixed; 4], Matrix)> {
        let bbox = self
            .doc
            .get(dict, "BBox")?
            .ok_or_else(|| Error::new("a form without a BBox"))?;
        let rect = self.doc.rectangle(&bbox)?;
        let matrix = match self.doc.get(dict, "Matrix")? {
            None => Matrix::IDENTITY,
            Some(Object::Array(a)) if a.len() == 6 => {
                let v = a
                    .iter()
                    .map(|o| self.doc.number(o))
                    .collect::<Result<Vec<_>>>()?;
                Matrix::new([v[0], v[1], v[2], v[3], v[4], v[5]])
            }
            Some(other) => {
                return Err(Error::new(format!("malformed Matrix {}", other.describe())));
            }
        };
        Ok((rect, matrix))
    }

    /// Draws a form: `q`, its `Matrix` on the CTM, the clip of its `BBox`,
    /// its content with its `Resources`, `Q` (ISO 32000-1 8.10.1,
    /// docs/adr/0027).
    fn form(&mut self, stream: &Stream, number: Option<u32>) -> Result<()> {
        self.form_with(stream, number, None).map(|_| ())
    }

    /// Draws a form, within its transparency group if it has one, or as
    /// the `G` of a soft mask, whose image is returned (docs/adr/0073).
    fn form_with(
        &mut self,
        stream: &Stream,
        number: Option<u32>,
        mask: Option<group::MaskSetup>,
    ) -> Result<Option<group::Layer>> {
        let dict = &stream.dict;
        if let Some(v) = dict.get(b"Ref".as_slice()) {
            return Err(Error::new(format!("unsupported Ref {}", v.describe())));
        }
        let group = self.group_attributes(dict)?;
        if let Some(t) = self.doc.get(dict, "FormType")?
            && t != Object::Int(1)
        {
            return Err(Error::new(format!("unsupported FormType {}", t.describe())));
        }
        let (rect, matrix) = self.form_geometry(dict)?;
        let resources = match self.doc.get_dict(dict, "Resources")? {
            Some(resources) => Cow::Owned(resources),
            None if self.doc.version() < (2, 0) => Cow::Borrowed(self.page_resources),
            None => Cow::Owned(Dict::new()),
        };
        if self.form_depth >= MAX_FORM_DEPTH {
            return Err(Error::new(format!(
                "forms nested deeper than {MAX_FORM_DEPTH}"
            )));
        }
        self.forms += 1;
        if self.forms > MAX_FORMS_IN_PAGE {
            return Err(Error::new(format!(
                "more than {MAX_FORMS_IN_PAGE} forms in a page"
            )));
        }
        let content = self.doc.stream_data(stream)?;
        self.form_bytes += content.len();
        if self.form_bytes > MAX_FORM_BYTES_IN_PAGE {
            return Err(Error::new(format!(
                "form contents larger than {MAX_FORM_BYTES_IN_PAGE} bytes in a page"
            )));
        }
        let mut ops = Vec::new();
        {
            let spaces = content::space_components(self.doc, Some(&resources));
            content::parse_into_with_spaces(&content, &mut ops, self.doc.version(), &spaces)?;
        }
        content::check_resources(self.doc, &resources, &ops)?;
        // A form whose OC is not visible is interpreted without painting
        // (docs/adr/0074).
        let visible = match dict.get(b"OC".as_slice()) {
            Some(oc) => self.optional_visible(oc)?,
            None => true,
        };
        // q
        self.save()?;
        let depth = self.stack.len();
        let pattern_base = self.pattern_base;
        let result = (|| {
            self.state.ctm = matrix.concat(&self.state.ctm)?;
            self.pattern_base = self.state.ctm;
            self.clip_rectangle(rect)?;
            let bounds = self.form_bounds;
            if self.marking.collecting() {
                self.form_bounds = Some((self.quad_of(rect)?, number));
            }
            let saved = std::mem::replace(&mut self.resources, resources);
            let fonts = std::mem::take(&mut self.fonts);
            self.form_depth += 1;
            let drawn =
                self.within_optional(visible, |r| r.run_group(group, mask, |r| r.run_ops(&ops)));
            self.form_depth -= 1;
            self.fonts = fonts;
            self.resources = saved;
            self.form_bounds = bounds;
            drawn
        })();
        self.pattern_base = pattern_base;
        // Q, whatever the content left on the stack
        self.stack.truncate(depth);
        let saved = self.stack.pop().expect("the state saved before the form");
        self.state = saved.graphics;
        // Do is allowed outside text objects. Clear any unfinished text from
        // an error inside the form before returning to the caller.
        self.text = saved.text;
        self.text_clip.clear();
        self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
        result
    }

    /// `q`, within the limit on its nesting (docs/adr/0030).
    fn save(&mut self) -> Result<()> {
        if self.stack.len() >= MAX_Q_DEPTH {
            return Err(Error::new(format!("q nested deeper than {MAX_Q_DEPTH}")));
        }
        self.stack.push(SavedState {
            graphics: self.state.clone(),
            text: self.text,
        });
        self.state.own_clip = false;
        Ok(())
    }

    /// The `ColorSpace` dictionary of the resources that an indirect
    /// reference gives, resolved at the first use of the reference in the
    /// page and then kept, whatever the number of the color operators and
    /// of the forms with the same reference (docs/adr/0057), with the
    /// default color spaces read once (docs/adr/0065).
    fn resolved_color_spaces(&mut self, reference: Ref) -> &Result<ResolvedColorSpaces> {
        let (doc, resources, functions) = (self.doc, &self.resources, &mut self.functions);
        let proof = self.separation.is_some();
        self.color_spaces.entry(reference).or_insert_with(|| {
            count_color_space_resolution();
            let dict = doc.get_dict(resources, "ColorSpace")?;
            let mut device = |device| with_default(doc, dict.as_ref(), device, functions, proof);
            let (gray, rgb, cmyk) = (
                device(Device::Gray),
                device(Device::Rgb),
                device(Device::Cmyk),
            );
            Ok(ResolvedColorSpaces {
                dict,
                gray,
                rgb,
                cmyk,
            })
        })
    }

    /// The color space of a name of the resources (`cs`, `CS`): also the
    /// Pattern space, by its name or as an array with its base
    /// (docs/adr/0072).
    fn color_space(&mut self, name: &[u8]) -> Result<Space> {
        if let Some(device) = Device::from_name(name) {
            return self.device_color_space(device).map(Space::Color);
        }
        if name == b"Pattern" {
            return Ok(Space::Pattern(None));
        }
        let space = match self.resources.get(b"ColorSpace".as_slice()) {
            Some(Object::Dict(spaces)) => spaces.get(name).cloned(),
            Some(Object::Ref(reference)) => {
                let reference = *reference;
                match self.resolved_color_spaces(reference) {
                    Ok(spaces) => spaces.dict.as_ref().and_then(|d| d.get(name)).cloned(),
                    Err(error) => return Err(error.clone()),
                }
            }
            Some(_) => self
                .doc
                .get_dict(&self.resources, "ColorSpace")?
                .and_then(|spaces| spaces.get(name).cloned()),
            None => None,
        };
        let space = space.ok_or_else(|| Error::new("no such color space in the resources"))?;
        match self.doc.resolve(&space)? {
            Object::Name(n) if n == b"Pattern" => Ok(Space::Pattern(None)),
            Object::Array(items) if items.first().and_then(Object::as_name) == Some(b"Pattern") => {
                match items.as_slice() {
                    [_] => Ok(Space::Pattern(None)),
                    [_, base] => Ok(Space::Pattern(Some(ColorSpace::load_cached(
                        self.doc,
                        base,
                        &mut self.functions,
                    )?))),
                    _ => Err(Error::new("malformed Pattern color space")),
                }
            }
            _ if self.separation.is_some() => {
                ColorSpace::load_for_proof(self.doc, &space, &mut self.functions).map(Space::Color)
            }
            _ => ColorSpace::load_cached(self.doc, &space, &mut self.functions).map(Space::Color),
        }
    }

    /// The space that the operators of a device color space select: the
    /// default color space of the resources, if they have one
    /// (docs/adr/0065).
    fn device_color_space(&mut self, device: Device) -> Result<ColorSpace> {
        let (doc, functions) = (self.doc, &mut self.functions);
        let proof = self.separation.is_some();
        match self.resources.get(b"ColorSpace".as_slice()) {
            Some(Object::Dict(spaces)) => with_default(doc, Some(spaces), device, functions, proof),
            Some(Object::Ref(reference)) => {
                let reference = *reference;
                match self.resolved_color_spaces(reference) {
                    Ok(spaces) => spaces.device(device).clone(),
                    Err(error) => Err(error.clone()),
                }
            }
            Some(_) => {
                let spaces = self.doc.get_dict(&self.resources, "ColorSpace")?;
                with_default(
                    self.doc,
                    spaces.as_ref(),
                    device,
                    &mut self.functions,
                    proof,
                )
            }
            None => Ok(ColorSpace::Device(device)),
        }
    }

    /// The space and the color of a device color operator (`g`, `rg`,
    /// `k` and their stroke forms): the device color, or the color of the
    /// default color space (docs/adr/0065).
    fn device_color(
        &mut self,
        device: Device,
        values: &[Fixed],
    ) -> Result<(Space, Option<Paint>, Option<Components>)> {
        let space = self.device_color_space(device)?;
        if self.separation.is_some() {
            let space = Space::Color(space);
            let paint = self.color_of(&space, "scn", values)?;
            return Ok((space, paint, None));
        }
        let color = match &space {
            ColorSpace::Device(d) => Some(d.rgb(values)),
            other => other.paint(values, self.state.rendering)?,
        };
        let values = kept(&space, values);
        Ok((Space::Color(space), color.map(Paint::Rgb), values))
    }

    /// The color after a space is selected, and its components to keep:
    /// nothing for the Pattern space (ISO 32000-2 8.6.6.2).
    fn initial_color(&self, space: &Space) -> Result<(Option<Paint>, Option<Components>)> {
        if self.separation.is_some()
            && let Space::Color(color) = space
        {
            return Ok((self.color_of(space, "scn", &color.initial_values())?, None));
        }
        match space {
            Space::Color(space) => Ok((
                space.initial(self.state.rendering)?.map(Paint::Rgb),
                kept(space, &space.initial_values()),
            )),
            Space::Pattern(_) => Ok((None, None)),
        }
    }

    /// The paint of `scn` or `SCN` with a pattern name (docs/adr/0072).
    fn pattern_operator(
        &mut self,
        op: &str,
        space: &Space,
        name: &[u8],
        components: Option<&Components>,
    ) -> Result<Option<Paint>> {
        match space {
            Space::Pattern(base) => self.pattern_paint(op, base.as_ref(), name, components),
            Space::Color(_) => Err(Error::new(format!(
                "{op} with a pattern in a color space that is not Pattern"
            ))),
        }
    }

    /// Converts the colors of spaces that take the rendering again, after
    /// the rendering intent or the black point compensation changed
    /// (docs/adr/0066).
    fn convert_colors_again(&mut self) -> Result<()> {
        if self.separation.is_some() {
            return Ok(());
        }
        let rendering = self.state.rendering;
        let again = |space: &Space, values: &Option<Components>| -> Result<Option<Option<Paint>>> {
            match (space, values) {
                (Space::Color(space), Some(values)) => Ok(Some(
                    space.paint(values.as_slice(), rendering)?.map(Paint::Rgb),
                )),
                _ => Ok(None),
            }
        };
        if let Some(fill) = again(&self.state.fill_space, &self.state.fill_values)? {
            self.state.fill = fill;
        }
        if let Some(stroke) = again(&self.state.stroke_space, &self.state.stroke_values)? {
            self.state.stroke = stroke;
        }
        Ok(())
    }

    /// The point of user space as the user path holds it (docs/adr/0027).
    fn user_point(x: Fixed, y: Fixed) -> (i64, i64) {
        (x.raw(), y.raw())
    }

    fn path_curve(
        &mut self,
        first: Option<(Fixed, Fixed)>,
        second: (Fixed, Fixed),
        end: (Fixed, Fixed),
    ) -> Result<()> {
        let no_point = || Error::new("curve without a current point");
        let c1 = match first {
            Some((x, y)) => self.point(x, y)?,
            None => self.path.current_point().ok_or_else(no_point)?,
        };
        let c2 = self.point(second.0, second.1)?;
        let p = self.point(end.0, end.1)?;
        let frame = self.curve_frame();
        self.path
            .curve_to_flat_within(c1, c2, p, &frame, self.state.path_flatness.raw() >> 24);
        if self.builds_user_path()? {
            let bound = scale_bound(&self.state.ctm);
            let limit = (((self.state.path_flatness.raw() as u128) << 32) / bound)
                .min(i64::MAX as u128) as i64;
            let c1 = match first {
                Some((x, y)) => Self::user_point(x, y),
                None => self.user_path.current_point().ok_or_else(no_point)?,
            };
            self.user_path.curve_to_flat(
                c1,
                Self::user_point(second.0, second.1),
                Self::user_point(end.0, end.1),
                limit,
            );
        }
        Ok(())
    }

    fn close_path(&mut self) {
        self.path.close();
        self.user_path.close();
    }

    fn op(&mut self, op: &Operator) -> Result<()> {
        // A `d1` glyph is painted in the color of the text: its color
        // operators are skipped (docs/adr/0075).
        if self.uncolored
            && matches!(
                op,
                Operator::FillCmyk(_)
                    | Operator::StrokeCmyk(_)
                    | Operator::FillGray(_)
                    | Operator::StrokeGray(_)
                    | Operator::FillRgb(_)
                    | Operator::StrokeRgb(_)
                    | Operator::FillSpace(_)
                    | Operator::StrokeSpace(_)
                    | Operator::FillComponents(_)
                    | Operator::StrokeComponents(_)
                    | Operator::FillColor(_)
                    | Operator::StrokeColor(_)
                    | Operator::FillPattern(..)
                    | Operator::StrokePattern(..)
            )
        {
            return Ok(());
        }
        match op {
            Operator::Save => self.save()?,
            Operator::InlineImage(image) => self.inline_image(image)?,
            Operator::Restore => {
                let saved = self.stack.pop().ok_or_else(|| Error::new("Q without q"))?;
                self.check_text_mode(saved.graphics.render_mode)?;
                self.state = saved.graphics;
                self.text = saved.text;
                // The masks above the restored state's are free (docs/adr/0027).
                self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
            }
            Operator::Concat(m) => self.state.ctm = m.concat(&self.state.ctm)?,
            Operator::LineWidth(w) => self.state.line_width = *w,
            Operator::Flatness(v) => {
                self.state.path_flatness = if *v == Fixed::ZERO {
                    DEFAULT_PATH_FLATNESS
                } else {
                    (*v).min(DEFAULT_PATH_FLATNESS)
                };
            }
            Operator::MoveTo(x, y) => {
                let p = self.point(*x, *y)?;
                self.path.move_to(p);
                if self.builds_user_path()? {
                    self.user_path.move_to(Self::user_point(*x, *y));
                }
            }
            Operator::LineTo(x, y) => {
                let p = self.point(*x, *y)?;
                self.path.line_to(p);
                if self.builds_user_path()? {
                    self.user_path.line_to(Self::user_point(*x, *y));
                }
            }
            Operator::CurveTo([x1, y1, x2, y2, x3, y3]) => {
                self.path_curve(Some((*x1, *y1)), (*x2, *y2), (*x3, *y3))?;
            }
            Operator::CurveFromCurrent([x2, y2, x3, y3]) => {
                self.path_curve(None, (*x2, *y2), (*x3, *y3))?;
            }
            Operator::CurveToRepeatedEnd([x1, y1, x3, y3]) => {
                self.path_curve(Some((*x1, *y1)), (*x3, *y3), (*x3, *y3))?;
            }
            Operator::ClosePath => self.close_path(),
            Operator::Rect([x, y, w, h]) => {
                // x y m, x+w y l, x+w y+h l, x y+h l, h (ISO 32000-1 8.5.2.1)
                let (x1, y1) = (x.checked_add(*w)?, y.checked_add(*h)?);
                let corners = [
                    self.point(*x, *y)?,
                    self.point(x1, *y)?,
                    self.point(x1, y1)?,
                    self.point(*x, y1)?,
                ];
                self.path.move_to(corners[0]);
                corners[1..].iter().for_each(|&c| self.path.line_to(c));
                self.path.close();
                if self.builds_user_path()? {
                    let corners = [(*x, *y), (x1, *y), (x1, y1), (*x, y1)]
                        .map(|(x, y)| Self::user_point(x, y));
                    self.user_path.move_to(corners[0]);
                    corners[1..].iter().for_each(|&c| self.user_path.line_to(c));
                    self.user_path.close();
                }
            }
            Operator::Fill => self.end_path(Some(FillRule::NonZero), false)?,
            Operator::FillEvenOdd => self.end_path(Some(FillRule::EvenOdd), false)?,
            Operator::Stroke => self.end_path(None, true)?,
            Operator::FillStroke => self.end_path(Some(FillRule::NonZero), true)?,
            Operator::FillStrokeEvenOdd => self.end_path(Some(FillRule::EvenOdd), true)?,
            Operator::CloseStroke
            | Operator::CloseFillStroke
            | Operator::CloseFillStrokeEvenOdd => {
                self.close_path();
                let rule = match op {
                    Operator::CloseFillStroke => Some(FillRule::NonZero),
                    Operator::CloseFillStrokeEvenOdd => Some(FillRule::EvenOdd),
                    _ => None,
                };
                self.end_path(rule, true)?;
            }
            Operator::EndPath => self.end_path(None, false)?,
            Operator::Clip => self.pending_clip = Some(FillRule::NonZero),
            Operator::ClipEvenOdd => self.pending_clip = Some(FillRule::EvenOdd),
            Operator::LineCap(cap) => {
                self.state.cap = match cap {
                    1 => Cap::Round,
                    2 => Cap::Square,
                    _ => Cap::Butt,
                }
            }
            Operator::LineJoin(join) => self.state.line_join = *join,
            Operator::MiterLimit(limit) => self.state.miter_limit = *limit,
            Operator::Dash(array, phase) => {
                self.state.dash = array.clone();
                self.state.dash_phase = *phase;
            }
            Operator::FillCmyk(v) => {
                (
                    self.state.fill_space,
                    self.state.fill,
                    self.state.fill_values,
                ) = self.device_color(Device::Cmyk, v)?;
            }
            Operator::StrokeCmyk(v) => {
                (
                    self.state.stroke_space,
                    self.state.stroke,
                    self.state.stroke_values,
                ) = self.device_color(Device::Cmyk, v)?;
            }
            Operator::FillGray(v) => {
                (
                    self.state.fill_space,
                    self.state.fill,
                    self.state.fill_values,
                ) = self.device_color(Device::Gray, &[*v])?;
            }
            Operator::StrokeGray(v) => {
                (
                    self.state.stroke_space,
                    self.state.stroke,
                    self.state.stroke_values,
                ) = self.device_color(Device::Gray, &[*v])?;
            }
            Operator::FillRgb(v) => {
                (
                    self.state.fill_space,
                    self.state.fill,
                    self.state.fill_values,
                ) = self.device_color(Device::Rgb, v)?;
            }
            Operator::StrokeRgb(v) => {
                (
                    self.state.stroke_space,
                    self.state.stroke,
                    self.state.stroke_values,
                ) = self.device_color(Device::Rgb, v)?;
            }
            Operator::FillSpace(name) => {
                let space = self.color_space(name)?;
                (self.state.fill, self.state.fill_values) = self.initial_color(&space)?;
                self.state.fill_space = space;
            }
            Operator::StrokeSpace(name) => {
                let space = self.color_space(name)?;
                (self.state.stroke, self.state.stroke_values) = self.initial_color(&space)?;
                self.state.stroke_space = space;
            }
            Operator::FillComponents(c) => {
                let space = &self.state.fill_space;
                let paint = self.color_of(space, "sc", c.as_slice())?;
                self.state.fill_values = space.kept(c.as_slice());
                self.state.fill = paint;
            }
            Operator::StrokeComponents(c) => {
                let space = &self.state.stroke_space;
                let paint = self.color_of(space, "SC", c.as_slice())?;
                self.state.stroke_values = space.kept(c.as_slice());
                self.state.stroke = paint;
            }
            Operator::FillColor(c) => {
                let space = &self.state.fill_space;
                let paint = self.color_of(space, "scn", c.as_slice())?;
                self.state.fill_values = space.kept(c.as_slice());
                self.state.fill = paint;
            }
            Operator::StrokeColor(c) => {
                let space = &self.state.stroke_space;
                let paint = self.color_of(space, "SCN", c.as_slice())?;
                self.state.stroke_values = space.kept(c.as_slice());
                self.state.stroke = paint;
            }
            Operator::FillPattern(name, c) => {
                let space = self.state.fill_space.clone();
                self.state.fill = self.pattern_operator("scn", &space, name, c.as_ref())?;
                self.state.fill_values = None;
            }
            Operator::StrokePattern(name, c) => {
                let space = self.state.stroke_space.clone();
                self.state.stroke = self.pattern_operator("SCN", &space, name, c.as_ref())?;
                self.state.stroke_values = None;
            }
            Operator::BeginMarked => self.marked_depth += 1,
            Operator::BeginOptional(name) => self.begin_optional(name)?,
            Operator::EndMarked => self.end_marked(),
            Operator::MarkPoint | Operator::BeginCompat | Operator::EndCompat => {}
            Operator::BeginText => self.text = Some(TextMatrices::new(Matrix::IDENTITY)),
            Operator::EndText => self.finish_text()?,
            Operator::Font(name, size) => {
                self.state.font = Some(self.font(name)?);
                self.state.font_size = *size;
            }
            Operator::HScale(v) => self.state.h_scale = v.checked_div(Fixed::from_int(100)?)?,
            Operator::RenderMode(m) => {
                self.check_text_mode(*m)?;
                self.state.render_mode = *m;
            }
            Operator::CharacterSpacing(value) => self.state.character_spacing = *value,
            Operator::WordSpacing(value) => self.state.word_spacing = *value,
            Operator::Leading(value) => self.state.leading = *value,
            Operator::Rise(value) => self.state.rise = *value,
            Operator::TextMatrix(m) => *self.text_matrices() = TextMatrices::new(*m),
            Operator::MoveText(x, y) => self.move_text_line(*x, *y)?,
            Operator::MoveTextSetLeading(x, y) => {
                self.state.leading = y.checked_neg()?;
                self.move_text_line(*x, *y)?;
            }
            Operator::NextTextLine => self.next_text_line()?,
            Operator::ShowText(s) => self.show_text(s)?,
            Operator::ShowTextArray(items) => self.show_text_array(items)?,
            Operator::ShowTextNextLine(s) => {
                self.next_text_line()?;
                self.show_text(s)?;
            }
            Operator::ShowTextWithSpacing(word, character, s) => {
                self.state.word_spacing = *word;
                self.state.character_spacing = *character;
                self.next_text_line()?;
                self.show_text(s)?;
            }
            Operator::ExtGState(name) => self.ext_gstate(name)?,
            Operator::RenderingIntent(intent) => {
                self.state.rendering.intent = *intent;
                self.convert_colors_again()?;
            }
            Operator::Do(name) => self.xobject(name)?,
            Operator::Shade(name) => {
                // No content is marked now: the tests mark meshes to try
                // the substitutions (docs/adr/0053, 0072).
                #[cfg(test)]
                if self.marking.collecting()
                    && shading::MARK_MESHES.with(std::cell::Cell::get)
                    && let Some(mesh) = shading::mesh_fallback(self.doc, &self.resources, name)?
                {
                    return self.mark_mesh(mesh.feature, mesh.object, mesh.bounds);
                }
                self.shade(name)?;
            }
        }
        Ok(())
    }
}

/// The matrix that places an appearance: the translation and the scaling
/// along the axes that take the bounding box of the `BBox` under the
/// `Matrix` to the `Rect`; none if that box has no width or no height
/// (ISO 32000-2 12.5.5, docs/adr/0076).
fn appearance_placement(
    [x0, y0, x1, y1]: [Fixed; 4],
    matrix: &Matrix,
    [rx0, ry0, rx1, ry1]: [Fixed; 4],
) -> Result<Option<Matrix>> {
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .into_iter()
        .map(|(x, y)| matrix.apply(x, y))
        .collect::<Result<Vec<_>>>()?;
    let xs = || corners.iter().map(|&(x, _)| x);
    let ys = || corners.iter().map(|&(_, y)| y);
    let (bx0, bx1) = (xs().min(), xs().max());
    let (by0, by1) = (ys().min(), ys().max());
    let (Some(bx0), Some(bx1), Some(by0), Some(by1)) = (bx0, bx1, by0, by1) else {
        return Ok(None);
    };
    let (width, height) = (bx1.checked_sub(bx0)?, by1.checked_sub(by0)?);
    if width == Fixed::ZERO || height == Fixed::ZERO {
        return Ok(None);
    }
    let sx = rx1.checked_sub(rx0)?.checked_div(width)?;
    let sy = ry1.checked_sub(ry0)?.checked_div(height)?;
    let e = rx0.checked_sub(bx0.checked_mul(sx)?)?;
    let f = ry0.checked_sub(by0.checked_mul(sy)?)?;
    Ok(Some(Matrix::new([sx, Fixed::ZERO, Fixed::ZERO, sy, e, f])))
}

/// Renders a page at `dpi`. The content is checked before anything is drawn.
pub fn render_page(doc: &Document, page: &Page, dpi: u32) -> Result<Canvas> {
    Session::single(doc, page, dpi).render(0)
}

/// Renders a page with the fonts of a cache shared by the pages of the
/// document (docs/adr/0011).
pub fn render_page_with(
    doc: &Document,
    page: &Page,
    dpi: u32,
    cache: &FontCache,
) -> Result<Canvas> {
    let mut ws = Workspace::default();
    let pictures = PictureCache::new();
    interpret(doc, page, dpi, true, (cache, &pictures), &mut ws)?;
    Ok(ws.canvas)
}

/// Interprets a page without drawing pixels: the content, the resources,
/// the fonts, the glyphs, the colors and the XObjects are read and checked
/// as `render_page` reads them (docs/adr/0002, docs/adr/0007).
pub fn check_page(doc: &Document, page: &Page, dpi: u32) -> Result<()> {
    Session::single(doc, page, dpi).check(0)
}

/// Checks a page with the fonts of a cache shared by the pages of the
/// document (docs/adr/0011).
pub fn check_page_with(doc: &Document, page: &Page, dpi: u32, cache: &FontCache) -> Result<()> {
    let pictures = PictureCache::new();
    interpret(
        doc,
        page,
        dpi,
        false,
        (cache, &pictures),
        &mut Workspace::default(),
    )
    .map(drop)
}

/// The buffers that a thread keeps between the pages it checks and renders
/// (docs/adr/0014): the operators, the stack of graphics states, the paths
/// of device space and of user space, the cells and pixels of filling, the
/// masks of the clips (docs/adr/0027), and the image.
#[derive(Default)]
pub struct Workspace {
    ops: Vec<Op<'static>>,
    stack: Vec<SavedState>,
    scratch: Scratch,
    glyph: Path,
    text_clip: Path,
    outline: Path,
    path: Path,
    canvas: Canvas,
    separation: Option<Separation>,
    segments: Vec<Segment>,
    strokes: StrokeScratch,
    dash: Vec<i64>,
    user_path: PathOf<i64>,
    user_outline: PathOf<i64>,
    user_strokes: StrokeScratchOf<i64>,
    /// The masks of the clips of the last page (docs/adr/0027).
    pub(crate) clips: ClipStack,
    quad: Path,
    /// The warnings of the substitutes of the last page (docs/adr/0067).
    substitutions: Vec<(usize, String)>,
    /// Reusable parser scratch buffers (docs/adr/0121).
    parse: content::ParseScratch,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread resolved the `ColorSpace` dictionary of
    /// some resources through an indirect reference (docs/adr/0057).
    pub(crate) static COLOR_SPACE_RESOLUTIONS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Counts, for the tests, a resolution of an indirect `ColorSpace`.
fn count_color_space_resolution() {
    #[cfg(test)]
    COLOR_SPACE_RESOLUTIONS.with(|count| count.set(count.get() + 1));
}

/// A `ColorSpace` dictionary of resources, resolved from an indirect
/// reference (docs/adr/0057).
struct ResolvedColorSpaces {
    /// The dictionary; `None` if the reference gives null.
    dict: Option<Dict>,
    /// For each device color space, the space that its operators select:
    /// the default color space of the dictionary, if it has one, or the
    /// error of reading it (docs/adr/0065).
    gray: Result<ColorSpace>,
    rgb: Result<ColorSpace>,
    cmyk: Result<ColorSpace>,
}

impl ResolvedColorSpaces {
    /// The space that the operators of the device color space select.
    fn device(&self, device: Device) -> &Result<ColorSpace> {
        match device {
            Device::Gray => &self.gray,
            Device::Rgb => &self.rgb,
            Device::Cmyk => &self.cmyk,
        }
    }
}

/// The space that the operators of a device color space select: the
/// default color space of the dictionary (`DefaultGray`, `DefaultRGB`,
/// `DefaultCMYK`) if it has one, which must have the components of the
/// device space, or the device space (ISO 32000-2 8.6.5.6, docs/adr/0065).
fn with_default(
    doc: &Document,
    spaces: Option<&Dict>,
    device: Device,
    functions: &mut crate::function::Cache,
    proof: bool,
) -> Result<ColorSpace> {
    let default = device.default_name();
    let Some(value) = spaces.map(|s| doc.get(s, default)).transpose()?.flatten() else {
        return Ok(ColorSpace::Device(device));
    };
    let space = if proof {
        ColorSpace::load_for_proof(doc, &value, functions)?
    } else {
        ColorSpace::load_cached(doc, &value, functions)?
    };
    if space.components() != device.components() {
        return Err(Error::new(format!(
            "{default} of {} components",
            space.components()
        )));
    }
    Ok(space)
}

/// The components of a color to keep: those of a space that takes the
/// rendering (docs/adr/0066).
fn kept(space: &ColorSpace, values: &[Fixed]) -> Option<Components> {
    space
        .takes_rendering()
        .then(|| Components::new(values))
        .flatten()
}

/// An empty `Vec` of operators of another content, in the allocation of
/// `ops` when the standard library reuses it.
fn recycle<'b>(mut ops: Vec<Op<'_>>) -> Vec<Op<'b>> {
    ops.clear();
    ops.into_iter().map(|_| unreachable!()).collect()
}

fn interpret(
    doc: &Document,
    page: &Page,
    dpi: u32,
    paint: bool,
    caches: Caches,
    ws: &mut Workspace,
) -> Result<PageLayout> {
    let at_page = |e: Error| e.at_page(page.index + 1);
    let mut ops: Vec<Op> = recycle(std::mem::take(&mut ws.ops));
    let result = interpret_ops(
        (doc, dpi, caches),
        page,
        paint,
        ws,
        &mut ops,
        true,
        &mut Marking::Strict,
    )
    .map_err(at_page);
    ws.ops = recycle(ops);
    result
}

/// The caches of the fonts and of the decoded images (docs/adr/0027).
type Caches<'d> = (&'d FontCache, &'d PictureCache);

/// What every page of a rendering shares: the document, the resolution and
/// the caches.
type Context<'d> = (&'d Document, u32, Caches<'d>);

fn interpret_ops<'c>(
    (doc, dpi, (cache, pictures)): Context,
    page: &'c Page,
    paint: bool,
    ws: &mut Workspace,
    ops: &mut Vec<Op<'c>>,
    parse: bool,
    marking: &mut Marking,
) -> Result<PageLayout> {
    // Operators parsed by the check of the page are given as they are.
    if parse {
        let spaces = content::space_components(doc, Some(&page.resources));
        content::parse_into_with_scratch(
            &page.contents,
            ops,
            doc.version(),
            &spaces,
            &mut ws.parse,
        )?;
    }
    content::check_resources(doc, &page.resources, ops)?;
    let layout = PageLayout::new(page, dpi)?;
    let PageLayout { width, height, ctm } = layout;
    if let Marking::WholePage = marking {
        fallback::paint_whole_page(&mut ws.canvas, &mut ws.scratch, width, height)?;
        return Ok(layout);
    }
    let mut canvas = std::mem::take(&mut ws.canvas);
    if paint && ws.separation.is_none() {
        canvas.reset(width, height);
    }
    let state = if ws.separation.is_some() {
        GraphicsState::separation(ctm)?
    } else {
        GraphicsState::initial(ctm)?
    };
    let mut renderer = Renderer {
        doc,
        cache,
        pictures,
        resources: Cow::Borrowed(&page.resources),
        page_resources: &page.resources,
        marking: std::mem::take(marking),
        op_number: 0,
        op_offset: 0,
        form_bounds: None,
        canvas,
        separation: ws.separation.take(),
        capture: None,
        transparency: group::Context::default(),
        group_depth: 0,
        group_pixels: 0,
        group_pixel_limit: (width * height) as u128 * group::MAX_PAGES_OF_GROUPS,
        width,
        height,
        frame: Frame::around(width, height, 0),
        paint,
        marked_depth: 0,
        hidden_from: None,
        glyph: std::mem::take(&mut ws.glyph),
        outline: std::mem::take(&mut ws.outline),
        scratch: std::mem::take(&mut ws.scratch),
        segments: std::mem::take(&mut ws.segments),
        strokes: std::mem::take(&mut ws.strokes),
        dash: std::mem::take(&mut ws.dash),
        user_path: std::mem::take(&mut ws.user_path),
        user_outline: std::mem::take(&mut ws.user_outline),
        user_strokes: std::mem::take(&mut ws.user_strokes),
        clips: std::mem::take(&mut ws.clips),
        pending_clip: None,
        forms: 0,
        form_bytes: 0,
        quad: std::mem::take(&mut ws.quad),
        state,
        stack: std::mem::take(&mut ws.stack),
        path: std::mem::take(&mut ws.path),
        text: None,
        text_clip: std::mem::take(&mut ws.text_clip),
        fonts: BTreeMap::new(),
        substitutions: {
            let mut substitutions = std::mem::take(&mut ws.substitutions);
            substitutions.clear();
            substitutions
        },
        color_spaces: BTreeMap::new(),
        functions: Default::default(),
        form_depth: 0,
        type3_depth: 0,
        uncolored: false,
        pattern_base: ctm,
        pattern_depth: 0,
        measure: None,
        glyph_plans: Vec::new(),
        glyph_serial: 0,
    };
    renderer.stack.clear();
    renderer.path.clear();
    renderer.text_clip.clear();
    renderer.user_path.clear();
    renderer.clips.clear();
    let result = (|| {
        if page.rendering_box != page.media_box {
            renderer.clip_rectangle(page.rendering_box)?;
        }
        renderer.run_ops(ops)?;
        renderer.flush_pending();
        renderer.draw_annotations(page, ctm)?;
        renderer.marking.finish(width, height)
    })();
    ws.canvas = renderer.canvas;
    ws.separation = renderer.separation;
    ws.glyph = renderer.glyph;
    ws.text_clip = renderer.text_clip;
    ws.outline = renderer.outline;
    ws.scratch = renderer.scratch;
    ws.stack = renderer.stack;
    ws.path = renderer.path;
    ws.segments = renderer.segments;
    ws.strokes = renderer.strokes;
    ws.dash = renderer.dash;
    ws.user_path = renderer.user_path;
    ws.user_outline = renderer.user_outline;
    ws.user_strokes = renderer.user_strokes;
    ws.clips = renderer.clips;
    ws.quad = renderer.quad;
    ws.substitutions = renderer.substitutions;
    *marking = renderer.marking;
    result.map(|()| layout)
}

/// A document to render at one resolution, with the cache of its fonts
/// shared by its pages, the check and the rendering, and the threads
/// (docs/adr/0011, docs/adr/0012). Pages are numbered from 0, as
/// [`Page::index`].
pub struct Session<'a> {
    doc: &'a Document,
    pages: Pages<'a>,
    dpi: u32,
    fonts: FontCache,
    /// The decoded images, shared by the pages, the check and the
    /// rendering (docs/adr/0027).
    pictures: PictureCache,
    /// The operators of each page that the check parsed, until the page is
    /// rendered; only for pages borrowed by [`Session::from_pages`], whose
    /// contents outlive the session (docs/adr/0015).
    parsed: Vec<Mutex<Option<PreparedPage<'a>>>>,
    /// The warnings of the fonts of each page that the check or the
    /// separation read, with their operators (docs/adr/0067, 0138).
    substitutions: Vec<Mutex<Vec<(usize, String)>>>,
}

/// One empty list of warnings for each page.
fn no_warnings(pages: usize) -> Vec<Mutex<Vec<(usize, String)>>> {
    (0..pages).map(|_| Mutex::new(Vec::new())).collect()
}

struct PreparedPage<'a> {
    ops: Vec<Op<'a>>,
    plan: Option<Plan>,
}

/// The pages of a session: its own, or borrowed.
enum Pages<'a> {
    Owned(Vec<Page>),
    Borrowed(&'a [Page]),
}

impl Pages<'_> {
    fn as_slice(&self) -> &[Page] {
        match self {
            Pages::Owned(v) => v,
            Pages::Borrowed(s) => s,
        }
    }
}

/// An error of [`Session::render_pages`].
#[derive(Debug)]
pub enum PageError<E> {
    /// An error of the rendering; the error names its page.
    Render(Error),
    /// The error that `consume` returned for a page.
    Consume(usize, E),
}

impl<'a> Session<'a> {
    pub fn new(doc: &'a Document, dpi: u32) -> Result<Session<'a>> {
        Session::with_jobs(doc, dpi, NonZeroUsize::MIN)
    }

    /// [`Session::new`], with the contents of the pages decoded on at most
    /// `jobs` threads ([`Document::pages_with`]).
    pub fn with_jobs(doc: &'a Document, dpi: u32, jobs: NonZeroUsize) -> Result<Session<'a>> {
        let pages = doc.pages_with(jobs)?;
        Ok(Session {
            doc,
            substitutions: no_warnings(pages.len()),
            pages: Pages::Owned(pages),
            dpi,
            fonts: FontCache::new(),
            pictures: PictureCache::new(),
            parsed: Vec::new(),
        })
    }

    /// A session of pages read before ([`Document::pages_with`]), which it
    /// borrows. The check of a page keeps the operators it parsed, and the
    /// rendering of the page uses them instead of parsing the content again
    /// (docs/adr/0015). The results are those of [`Session::new`].
    pub fn from_pages(doc: &'a Document, pages: &'a [Page], dpi: u32) -> Session<'a> {
        Session {
            doc,
            pages: Pages::Borrowed(pages),
            dpi,
            fonts: FontCache::new(),
            pictures: PictureCache::new(),
            parsed: pages.iter().map(|_| Mutex::new(None)).collect(),
            substitutions: no_warnings(pages.len()),
        }
    }

    /// The session, whose fonts that are neither embedded nor bundled are
    /// drawn with the system fonts of `dirs` (docs/adr/0078). It is called
    /// before any page is checked or rendered.
    pub fn with_system_font_dirs(self, dirs: Vec<PathBuf>) -> Session<'a> {
        Session {
            fonts: FontCache::with_system_font_dirs(dirs),
            ..self
        }
    }

    /// A session of one page, which is its page 0.
    fn single(doc: &'a Document, page: &Page, dpi: u32) -> Session<'a> {
        Session {
            doc,
            pages: Pages::Owned(vec![page.clone()]),
            dpi,
            fonts: FontCache::new(),
            pictures: PictureCache::new(),
            parsed: Vec::new(),
            substitutions: no_warnings(1),
        }
    }

    pub fn page_count(&self) -> usize {
        self.pages.as_slice().len()
    }

    /// The resolved pages of the session (docs/adr/0121).
    pub fn pages(&self) -> &[Page] {
        self.pages.as_slice()
    }

    fn no_page(&self, page: usize) -> Error {
        Error::new(format!(
            "page {} does not exist: the document has {} pages",
            page + 1,
            self.pages.as_slice().len()
        ))
    }

    fn page(&self, page: usize) -> Result<&Page> {
        self.pages
            .as_slice()
            .get(page)
            .ok_or_else(|| self.no_page(page))
    }

    /// Checks one page, as [`check_page`].
    pub fn check(&self, page: usize) -> Result<()> {
        check_page_with(self.doc, self.page(page)?, self.dpi, &self.fonts)
    }

    /// Renders one page, as [`render_page`].
    pub fn render(&self, page: usize) -> Result<Canvas> {
        render_page_with(self.doc, self.page(page)?, self.dpi, &self.fonts)
    }

    /// Renders one page and returns its geometry-v1 metadata (docs/adr/0088).
    /// The argument is a zero-based session index.
    pub fn render_geometry_v1(&self, page: usize) -> Result<(Canvas, PageGeometry)> {
        let mut ws = Workspace::default();
        let layout = self.render_to_workspace(&mut ws, page)?;
        let source = self.page(page)?;
        let geometry = PageGeometry::new(self.doc, source, self.dpi, layout)
            .map_err(|error| error.at_page(source.index + 1))?;
        Ok((ws.canvas, geometry))
    }

    /// Renders a page into the separate process and spot planes (docs/adr/0086).
    /// A supplied CMYK profile takes precedence over a PDF/X output intent.
    pub fn render_separations(
        &self,
        page: usize,
        profile: Option<&[u8]>,
    ) -> Result<(Planar, PageGeometry)> {
        self.render_proof_page(page, profile)
            .map(|(proof, geometry)| (proof.into_planar(), geometry))
    }

    /// Separates one page for reusable soft-proof output (docs/adr/0086).
    pub fn render_proof_page(
        &self,
        page: usize,
        profile: Option<&[u8]>,
    ) -> Result<(ProofPage, PageGeometry)> {
        self.render_proof_page_with(page, profile, None)
    }

    pub(crate) fn render_rip_page(
        &self,
        page: usize,
        profile: Option<&[u8]>,
        spots: &BTreeMap<Vec<u8>, Arc<crate::color::Tint>>,
        has_finishes: bool,
        unprinted: &BTreeSet<Vec<u8>>,
    ) -> Result<(Planar, PageGeometry, crate::rip_input::Digest)> {
        let production = separation::RipPolicy {
            spots,
            has_finishes,
            unprinted,
        };
        self.render_proof_page_with(page, profile, Some(production))
            .map(|(proof, geometry)| {
                let profile = proof.profile_sha256();
                (proof.into_planar(), geometry, profile)
            })
    }

    fn render_proof_page_with(
        &self,
        page: usize,
        profile: Option<&[u8]>,
        production: Option<separation::RipPolicy<'_>>,
    ) -> Result<(ProofPage, PageGeometry)> {
        let source = self.page(page)?;
        let at_page = |e: Error| e.at_page(source.index + 1);
        let dictionary = self.doc.page_dictionary(source).map_err(at_page)?;
        separation::check_page_group(self.doc, &dictionary).map_err(at_page)?;
        let profile = separation::profile(self.doc, &dictionary, profile).map_err(at_page)?;
        let layout = PageLayout::new(source, self.dpi).map_err(at_page)?;
        let mut separation = Separation::new(&layout, profile).map_err(at_page)?;
        // Only the plates of a RIP job are scanned by the centers of the
        // pixels (docs/adr/0151).
        let scan = match production {
            Some(production) => {
                separation.configure_rip(production).map_err(at_page)?;
                Scan::Centers
            }
            None => Scan::Coverage,
        };
        let mut ws = Workspace {
            separation: Some(separation),
            scratch: Scratch::scanning(scan),
            ..Workspace::default()
        };
        let layout = self.render_to_workspace(&mut ws, page)?;
        self.keep_substitutions(&mut ws, page);
        let geometry = PageGeometry::new(self.doc, source, self.dpi, layout).map_err(at_page)?;
        Ok((ws.separation.expect("the planar target").finish(), geometry))
    }

    /// Checks one page in the buffers of `ws`.
    pub fn check_with(&self, ws: &mut Workspace, page: usize) -> Result<()> {
        let Pages::Borrowed(pages) = self.pages else {
            interpret(
                self.doc,
                self.page(page)?,
                self.dpi,
                false,
                (&self.fonts, &self.pictures),
                ws,
            )?;
            self.keep_substitutions(ws, page);
            return Ok(());
        };
        let p: &'a Page = pages.get(page).ok_or_else(|| self.no_page(page))?;
        let mut ops = Vec::with_capacity(content::estimated_ops(p.contents.len()));
        interpret_ops(
            (self.doc, self.dpi, (&self.fonts, &self.pictures)),
            p,
            false,
            ws,
            &mut ops,
            true,
            &mut Marking::Strict,
        )
        .map_err(|e| e.at_page(p.index + 1))?;
        self.keep_substitutions(ws, page);
        let mut slot = self.parsed[page].lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(PreparedPage { ops, plan: None });
        }
        Ok(())
    }

    /// Keeps the warnings of the fonts of the page that `ws` checked or
    /// separated.
    fn keep_substitutions(&self, ws: &mut Workspace, page: usize) {
        if let Some(slot) = self.substitutions.get(page) {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut ws.substitutions);
        }
    }

    /// The warnings of the checked or separated pages, in the order of
    /// `pages`: on a page, the substitutes (docs/adr/0067), the missing
    /// glyphs of a separation (docs/adr/0138) and the `notices` of the mark
    /// mode, in the order of their operators (docs/adr/0062).
    pub(crate) fn page_warnings(&self, pages: &[usize], notices: &[FallbackNotice]) -> Vec<String> {
        pages
            .iter()
            .flat_map(|&page| {
                let mut warnings: Vec<(usize, String)> = self
                    .substitutions
                    .get(page)
                    .map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).clone())
                    .unwrap_or_default();
                warnings.extend(
                    notices
                        .iter()
                        .filter(|notice| notice.page == page)
                        .map(|notice| (notice.operation, notice.to_string())),
                );
                warnings.sort_by_key(|&(operation, _)| operation);
                warnings.into_iter().map(|(_, warning)| warning)
            })
            .collect()
    }

    /// Renders one page in the buffers of `ws`; the image stays in `ws`
    /// until the next page.
    pub fn render_with<'w>(&self, ws: &'w mut Workspace, page: usize) -> Result<&'w Canvas> {
        self.render_to_workspace(ws, page)?;
        Ok(&ws.canvas)
    }

    fn render_to_workspace(&self, ws: &mut Workspace, page: usize) -> Result<PageLayout> {
        let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::RenderToWorkspace);
        let result = if let Pages::Borrowed(pages) = self.pages
            && let Some(p) = pages.get(page)
            && let Some(PreparedPage { mut ops, plan }) = self.parsed[page]
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        {
            interpret_ops(
                (self.doc, self.dpi, (&self.fonts, &self.pictures)),
                p,
                true,
                ws,
                &mut ops,
                false,
                &mut plan.map_or(Marking::Strict, Plan::replay),
            )
            .map_err(|e| e.at_page(p.index + 1))
        } else {
            interpret(
                self.doc,
                self.page(page)?,
                self.dpi,
                true,
                (&self.fonts, &self.pictures),
                ws,
            )
        };
        crate::profile::add_canvas_fill_ns(ws.scratch.take_canvas_fill_ns());
        result
    }

    /// Checks the pages on at most `jobs` threads, and returns the error of
    /// the first page of `pages` that fails, whatever the threads do
    /// ([`crate::parallel::run`]).
    pub fn check_pages(&self, pages: &[usize], jobs: NonZeroUsize) -> Result<()> {
        pages.iter().try_for_each(|&p| self.page(p).map(|_| ()))?;
        crate::parallel::run_with(pages.len(), jobs, Workspace::default, |ws, k| {
            let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::CheckPages);
            self.check_with(ws, pages[k])
        })
        .map_err(|(_, e)| e)
    }

    /// Preflights the borrowed pages for the CLI's explicit mark mode.
    pub(crate) fn check_pages_mark(
        &self,
        pages: &[usize],
        jobs: NonZeroUsize,
    ) -> Result<Vec<FallbackNotice>> {
        let Pages::Borrowed(source) = self.pages else {
            return Err(Error::new("mark mode needs borrowed pages"));
        };
        pages.iter().try_for_each(|&p| self.page(p).map(|_| ()))?;
        crate::parallel::run_with(pages.len(), jobs, Workspace::default, |ws, k| {
            let _phase = crate::profile::PhaseGuard::enter(crate::profile::Phase::CheckPages);
            let index = pages[k];
            let page = &source[index];
            let mut ops = Vec::with_capacity(content::estimated_ops(page.contents.len()));
            let mut marking = Marking::Collect(Plan::default());
            interpret_ops(
                (self.doc, self.dpi, (&self.fonts, &self.pictures)),
                page,
                false,
                ws,
                &mut ops,
                true,
                &mut marking,
            )
            .map_err(|e| e.at_page(page.index + 1))?;
            self.keep_substitutions(ws, index);
            let Marking::Collect(plan) = marking else {
                unreachable!("preflight returns its collection")
            };
            *self.parsed[index].lock().unwrap_or_else(|e| e.into_inner()) = Some(PreparedPage {
                ops,
                plan: Some(plan),
            });
            Ok(())
        })
        .map_err(|(_, e)| e)?;
        let mut notices = Vec::new();
        for &index in pages {
            let slot = self.parsed[index].lock().unwrap_or_else(|e| e.into_inner());
            if let Some(plan) = slot.as_ref().and_then(|prepared| prepared.plan.as_ref()) {
                notices.extend(plan.notices(source[index].index + 1, index));
            }
        }
        Ok(notices)
    }

    /// Renders the pages on at most `jobs` threads and gives each image to
    /// `consume` on the thread that rendered it, once per page and in any
    /// order. After an error, no new page is started; the error returned is
    /// the one of the first page of `pages` that failed, whatever the threads
    /// do ([`crate::parallel::run`]).
    pub fn render_pages<E, F>(
        &self,
        pages: &[usize],
        jobs: NonZeroUsize,
        consume: F,
    ) -> std::result::Result<(), PageError<E>>
    where
        E: Send,
        F: Fn(usize, &Canvas) -> std::result::Result<(), E> + Sync,
    {
        self.render_pages_with(pages, jobs, || (), |(), page, canvas| consume(page, canvas))
    }

    /// Like [`render_pages`], but allocates one `S` per worker thread with `init`
    /// and passes it to `consume` for every page rendered by that worker.
    pub fn render_pages_with<S, E, I, F>(
        &self,
        pages: &[usize],
        jobs: NonZeroUsize,
        init: I,
        consume: F,
    ) -> std::result::Result<(), PageError<E>>
    where
        E: Send,
        I: Fn() -> S + Sync,
        F: Fn(&mut S, usize, &Canvas) -> std::result::Result<(), E> + Sync,
    {
        pages
            .iter()
            .try_for_each(|&p| self.page(p).map(|_| ()))
            .map_err(PageError::Render)?;
        crate::parallel::run_with(
            pages.len(),
            jobs,
            || (Workspace::default(), init()),
            |(ws, state), k| {
                let canvas = self.render_with(ws, pages[k]).map_err(PageError::Render)?;
                crate::profile::add_worker_page();
                consume(state, pages[k], canvas).map_err(|e| PageError::Consume(pages[k], e))
            },
        )
        .map_err(|(_, e)| e)
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
pub(crate) mod image_tests;

#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod limit_tests;

#[cfg(test)]
mod stroke_tests;

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod join_tests;

#[cfg(test)]
mod affine_tests;

#[cfg(test)]
mod clip_tests;

#[cfg(test)]
mod shading_tests;

#[cfg(test)]
mod text_tests;

#[cfg(test)]
mod dynamic_annotation_tests;

#[cfg(test)]
mod annotation_tests;

#[cfg(test)]
mod fallback_tests;

#[cfg(test)]
mod color_space_tests;

#[cfg(test)]
mod optional_tests;

#[cfg(test)]
mod type3_tests;

#[cfg(test)]
mod ext_gstate_tests;

#[cfg(test)]
mod adr0072_tests;

#[cfg(test)]
mod adr0073_tests;

#[cfg(test)]
mod adr0068_tests;
