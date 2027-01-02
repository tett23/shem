//! Shadings: function-based, axial, radial and mesh (docs/adr/0033,
//! docs/adr/0072), and the axial and radial ones on the plates
//! (docs/adr/0142).

use super::Renderer;
use super::mesh::{Mesh, PaintPixel};
use crate::color::{ColorSpace, Rendering};
use crate::error::{Error, Result};
use crate::fixed::bounds::Bounds;
use crate::fixed::{Fixed, Matrix, math, round_shift};
use crate::function::{self, Function};
use crate::pdf::{Dict, Document, Object};
use std::sync::Arc;
use steps::{Axis, Points};
use table::Table;

mod steps;
mod table;

const ONE: u128 = 1 << 32;
type UserPoint = (i64, i64);

#[cfg(test)]
pub(super) use test_fallback::{MARK_MESHES, mesh_fallback};

impl Renderer<'_> {
    /// `sh`: paints a shading of the resources over the clip, within its
    /// `BBox` in user space; `Background` is not used (docs/adr/0072).
    pub(super) fn shade(&mut self, name: &[u8]) -> Result<()> {
        self.painting(false, |r| r.shade_within(name))
    }

    /// `sh` as an object that [`Renderer::painting`] composites
    /// (docs/adr/0073).
    fn shade_within(&mut self, name: &[u8]) -> Result<()> {
        let shadings = match self.resources.get(b"Shading".as_slice()) {
            Some(Object::Dict(dict)) => std::borrow::Cow::Borrowed(dict),
            _ => std::borrow::Cow::Owned(
                self.doc
                    .get_dict(&self.resources, "Shading")?
                    .unwrap_or_default(),
            ),
        };
        let object = shadings.get(name).ok_or_else(|| {
            Error::new(format!(
                "no shading {} in the resources",
                String::from_utf8_lossy(name)
            ))
        })?;
        let plates = self.separation.is_some() && self.paints();
        let shading = Shading::load_with(self.doc, object, &mut self.functions, plates)?;
        let ctm = self.state.ctm;
        match shading.bbox {
            Some(bbox) => {
                self.save()?;
                let depth = self.stack.len();
                let result = self
                    .clip_rectangle(bbox)
                    .and_then(|()| self.paint_shading(&shading, ctm));
                self.stack.truncate(depth);
                let saved = self.stack.pop().expect("the state saved for the BBox");
                self.state = saved.graphics;
                self.clips.truncate(self.state.clip.map_or(0, |i| i + 1));
                result
            }
            None => self.paint_shading(&shading, ctm),
        }
    }

    /// Paints a shading placed by `matrix` over the clip.
    fn paint_shading(&mut self, shading: &Shading, matrix: Matrix) -> Result<()> {
        if self.separation.is_some() && self.paints() {
            return self.shade_plates(shading, matrix);
        }
        let rendering = self.state.rendering;
        let clip = self.state.clip.map(|i| self.clips.get(i));
        let bounds = if !self.paints() {
            None
        } else {
            match clip {
                Some(clip) => clip.bounds(),
                None => Some((0, 0, self.width, self.height)),
            }
        };
        let (canvas, capture) = (&mut self.canvas, &mut self.capture);
        shading.paint(
            matrix,
            (self.width, self.height),
            bounds.unwrap_or((0, 0, 0, 0)),
            rendering,
            &|x, y| clip.is_none_or(|clip| clip.value(x, y) > 0),
            &mut |x, y, rgb| {
                let coverage = clip.map_or(255, |clip| clip.value(x, y));
                if coverage > 0 {
                    crate::raster::paint_on(canvas, capture.as_mut(), x, y, coverage, rgb);
                }
            },
        )
    }
}

/// A shading dictionary or stream (ISO 32000-2 8.7.4.5).
pub(super) struct Shading {
    space: ColorSpace,
    colors: Colors,
    /// The components of `Background`, for the shading patterns.
    pub(super) background: Option<Vec<Fixed>>,
    pub(super) bbox: Option<[Fixed; 4]>,
    kind: Kind,
}

/// How the values of a point become the components of its color.
enum Colors {
    /// The linear segments of Golem's gradients (docs/adr/0033): the
    /// position from 0 to 1 is the value.
    Segments(Vec<Segment>),
    /// One function of the values to the components, or one function of
    /// them to each component.
    Functions(Vec<Arc<Function>>),
    /// The values are the components.
    Direct,
}

enum Kind {
    /// Type 1: the function of the point of `Domain` that `Matrix` maps.
    Function { domain: [Fixed; 4], matrix: Matrix },
    /// Types 2 and 3.
    Gradient {
        geometry: Geometry,
        domain: [Fixed; 2],
        extend: [bool; 2],
    },
    /// Types 4 to 7.
    Mesh(Mesh),
}

fn malformed(what: &str) -> Error {
    Error::new(format!("invalid shading {what}"))
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

fn required(doc: &Document, dict: &Dict, key: &str) -> Result<Object> {
    doc.get(dict, key)?
        .ok_or_else(|| Error::new(format!("shading without {key}")))
}

fn optional_numbers(doc: &Document, dict: &Dict, key: &str) -> Result<Option<Vec<Fixed>>> {
    match doc.get(dict, key)? {
        None => Ok(None),
        Some(Object::Array(values)) => values
            .iter()
            .map(|v| doc.number(v))
            .collect::<Result<Vec<_>>>()
            .map(Some),
        Some(other) => Err(unsupported(key, &other)),
    }
}

fn numbers(doc: &Document, dict: &Dict, key: &str) -> Result<Vec<Fixed>> {
    optional_numbers(doc, dict, key)?.ok_or_else(|| Error::new(format!("shading without {key}")))
}

impl Shading {
    pub(super) fn load(
        doc: &Document,
        object: &Object,
        cache: &mut function::Cache,
    ) -> Result<Shading> {
        Self::load_with(doc, object, cache, false)
    }

    /// [`Shading::load`], for the plates without replacing the ICC profiles
    /// that cannot be read.
    fn load_with(
        doc: &Document,
        object: &Object,
        cache: &mut function::Cache,
        plates: bool,
    ) -> Result<Shading> {
        let resolved = doc.resolve(object)?;
        let (dict, stream) = match &resolved {
            Object::Dict(dict) => (dict, None),
            Object::Stream(stream) => (&stream.dict, Some(stream)),
            _ => return Err(Error::new("shading is not a dictionary")),
        };
        let kind = required(doc, dict, "ShadingType")?;
        let kind_number = match kind.as_int() {
            Some(n @ 1..=7) => n,
            _ => return Err(unsupported("ShadingType", &kind)),
        };
        let space_object = required(doc, dict, "ColorSpace")?;
        if space_object.as_name() == Some(b"Pattern")
            || matches!(&space_object, Object::Array(a) if a.first().and_then(Object::as_name) == Some(b"Pattern"))
        {
            return Err(Error::new("unsupported shading ColorSpace Pattern"));
        }
        let space = if plates {
            ColorSpace::load_for_proof(doc, &space_object, cache)?
        } else {
            ColorSpace::load_cached(doc, &space_object, cache)?
        };
        let background = optional_numbers(doc, dict, "Background")?;
        if background
            .as_ref()
            .is_some_and(|b| b.len() != space.components())
        {
            return Err(malformed("Background"));
        }
        let bbox = match optional_numbers(doc, dict, "BBox")? {
            None => None,
            Some(values) => {
                let [x0, y0, x1, y1]: [Fixed; 4] =
                    values.try_into().map_err(|_| malformed("BBox"))?;
                Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
            }
        };
        if let Some(alias) = doc.get(dict, "AntiAlias")?
            && !matches!(alias, Object::Bool(_))
        {
            return Err(malformed("AntiAlias"));
        }
        let inputs = if kind_number == 1 { 2 } else { 1 };
        let function = doc.get(dict, "Function")?;
        let mut colors = match &function {
            Some(function) => {
                Colors::Functions(functions(doc, function, inputs, space.components(), cache)?)
            }
            None if kind_number <= 3 => return Err(Error::new("shading without Function")),
            None => Colors::Direct,
        };
        if function.is_some() && matches!(space, ColorSpace::Indexed(_)) {
            return Err(Error::new("a Function in an Indexed shading"));
        }
        let kind = match kind_number {
            1 => {
                let domain = match optional_numbers(doc, dict, "Domain")? {
                    None => [Fixed::ZERO, Fixed::ONE, Fixed::ZERO, Fixed::ONE],
                    Some(v) => v.try_into().map_err(|_| malformed("Domain"))?,
                };
                if domain[0] > domain[1] || domain[2] > domain[3] {
                    return Err(malformed("Domain"));
                }
                let matrix = match optional_numbers(doc, dict, "Matrix")? {
                    None => Matrix::IDENTITY,
                    Some(v) => Matrix::new(v.try_into().map_err(|_| malformed("Matrix"))?),
                };
                Kind::Function { domain, matrix }
            }
            2 | 3 => {
                let domain = match optional_numbers(doc, dict, "Domain")? {
                    None => [Fixed::ZERO, Fixed::ONE],
                    Some(v) => v.try_into().map_err(|_| malformed("Domain"))?,
                };
                let extend = match doc.get(dict, "Extend")? {
                    None => [false, false],
                    Some(Object::Array(values)) => match values.as_slice() {
                        [lo, hi] => match (doc.resolve(lo)?, doc.resolve(hi)?) {
                            (Object::Bool(lo), Object::Bool(hi)) => [lo, hi],
                            _ => return Err(malformed("Extend")),
                        },
                        _ => return Err(malformed("Extend")),
                    },
                    Some(other) => return Err(unsupported("Extend", &other)),
                };
                // Golem's segments keep their colors when the position is
                // the value (docs/adr/0033).
                if domain == [Fixed::ZERO, Fixed::ONE]
                    && let Some(function) = &function
                    && let Ok(segments) = segments(doc, function, space.components())
                {
                    colors = Colors::Segments(segments);
                }
                Kind::Gradient {
                    geometry: Geometry::load(doc, dict, kind_number)?,
                    domain,
                    extend,
                }
            }
            _ => {
                let Some(stream) = stream else {
                    return Err(Error::new("a mesh shading is not a stream"));
                };
                let parameters = match colors {
                    Colors::Direct => space.components(),
                    _ => 1,
                };
                Kind::Mesh(Mesh::load(doc, stream, kind_number, parameters)?)
            }
        };
        Ok(Shading {
            space,
            colors,
            background,
            bbox,
            kind,
        })
    }

    pub(super) fn space(&self) -> &ColorSpace {
        &self.space
    }

    /// The number of a type that is not painted on the plates
    /// (docs/adr/0142).
    pub(super) fn type_without_plates(&self) -> Option<i64> {
        match &self.kind {
            Kind::Gradient { .. } => None,
            Kind::Function { .. } => Some(1),
            Kind::Mesh(mesh) => Some(mesh.kind()),
        }
    }

    /// Calls `f` with the components of the values of a point.
    fn components<T>(&self, values: &[Fixed], f: impl FnOnce(&[Fixed]) -> Result<T>) -> Result<T> {
        match &self.colors {
            Colors::Direct => f(values),
            Colors::Functions(functions) => {
                let components = if let [function] = functions.as_slice() {
                    function.eval(values)?
                } else {
                    functions
                        .iter()
                        .map(|f| f.eval(values).map(|v| v[0]))
                        .collect::<Result<Vec<_>>>()?
                };
                f(&components)
            }
            Colors::Segments(segments) => {
                let position = values[0].raw() as u64;
                let components = segment_components(segments, position)?;
                f(&components[..self.space.components()])
            }
        }
    }

    /// The color of `Background` (docs/adr/0072).
    pub(super) fn background(&self, rendering: Rendering) -> Result<Option<[u8; 3]>> {
        match &self.background {
            Some(values) => self.space.paint(values, rendering),
            None => Ok(None),
        }
    }

    /// The range of each value of a point: the position of a gradient, or
    /// the values of a mesh. None for the functions of two inputs.
    fn value_ranges(&self) -> Option<Vec<Bounds>> {
        match &self.kind {
            Kind::Function { .. } => None,
            Kind::Gradient { domain, .. } => Some(vec![Bounds::new(domain[0], domain[1])]),
            Kind::Mesh(mesh) => mesh.value_ranges(),
        }
    }

    /// The bounds of the components of the values of ranges.
    fn component_bounds(&self, values: &[Bounds]) -> Option<Vec<Bounds>> {
        match (&self.colors, values) {
            (Colors::Direct, _) => Some(values.to_vec()),
            (Colors::Segments(segments), &[position]) => {
                let mut components = segment_bounds(segments, position)?.to_vec();
                components.truncate(self.space.components());
                Some(components)
            }
            (Colors::Functions(functions), &[value]) => match functions.as_slice() {
                [function] => function.bounds(value),
                _ => functions
                    .iter()
                    .map(|f| f.bounds(value).map(|v| v[0]))
                    .collect(),
            },
            _ => None,
        }
    }

    /// Paints the shading placed by `matrix` (shading space to device
    /// space) on the pixels of `bounds` of a canvas of `size` that `covers`
    /// holds, calling `paint(x, y, rgb)` with each pixel that it colors.
    /// The pixels that `covers` does not hold may be painted too.
    pub(super) fn paint(
        &self,
        matrix: Matrix,
        size: (usize, usize),
        bounds: (usize, usize, usize, usize),
        rendering: Rendering,
        covers: &dyn Fn(usize, usize) -> bool,
        paint: &mut dyn FnMut(usize, usize, [u8; 3]),
    ) -> Result<()> {
        let ranges = self.value_ranges();
        let color_bounds = |values: &[Bounds]| {
            self.space
                .rgb_bounds(&self.component_bounds(values)?, rendering)
        };
        // Without an error at any value, the pixels out of the clip need no
        // color; else they show the error that they always did.
        let total = ranges
            .as_deref()
            .is_some_and(|ranges| color_bounds(ranges).is_some());
        let covers = |x, y| !total || covers(x, y);
        let exact = |values: &[Fixed]| -> Result<Option<[u8; 3]>> {
            self.components(values, |c| self.space.paint(c, rendering))
        };
        let pixels = (bounds.2 - bounds.0) * (bounds.3 - bounds.1);
        let table = match ranges.as_deref() {
            Some(&[range]) if self.space.visible() => Table::new(range, pixels),
            _ => None,
        };
        let Some(mut table) = table else {
            return self.values(matrix, size, bounds, &covers, &mut |x, y, values| {
                if let Some(rgb) = exact(values)? {
                    paint(x, y, rgb);
                }
                Ok(())
            });
        };
        self.values(matrix, size, bounds, &covers, &mut |x, y, values| {
            let rgb = table.color(
                values[0],
                |value| exact(&[value]).map(|rgb| rgb.expect("a visible space paints")),
                |cell| color_bounds(&[cell])?.constant(),
            )?;
            paint(x, y, rgb);
            Ok(())
        })
    }

    /// Calls `f(x, y, components)` with each pixel of `bounds` that the
    /// shading placed by `matrix` covers and `covers` holds; the others may
    /// come too. The checks that do not depend on the pixels run with empty
    /// bounds too.
    pub(super) fn visit(
        &self,
        matrix: Matrix,
        size: (usize, usize),
        bounds: (usize, usize, usize, usize),
        covers: &dyn Fn(usize, usize) -> bool,
        f: &mut PaintPixel<'_>,
    ) -> Result<()> {
        let total = self
            .value_ranges()
            .is_some_and(|ranges| self.component_bounds(&ranges).is_some());
        let covers = |x, y| !total || covers(x, y);
        self.values(matrix, size, bounds, &covers, &mut |x, y, values| {
            self.components(values, |c| f(x, y, c))
        })
    }

    /// Calls `f(x, y, values)` with the values of the pixels of
    /// [`Shading::visit`].
    fn values(
        &self,
        matrix: Matrix,
        size: (usize, usize),
        bounds: (usize, usize, usize, usize),
        covers: &dyn Fn(usize, usize) -> bool,
        f: &mut PaintPixel<'_>,
    ) -> Result<()> {
        let (x0, y0, x1, y1) = bounds;
        // An empty row has no first pixel to start from.
        let rows = if x0 < x1 { y0..y1 } else { 0..0 };
        match &self.kind {
            Kind::Mesh(mesh) => mesh.paint(matrix, bounds, &mut |x, y, values| {
                if covers(x, y) {
                    f(x, y, values)?;
                }
                Ok(())
            }),
            Kind::Function {
                domain,
                matrix: placement,
            } => {
                let Some(inverse) = Inverse::new(placement.concat(&matrix)?)? else {
                    return Ok(());
                };
                corners(&inverse, size)?;
                let points = Points::new(&inverse);
                rows.clone().try_for_each(|y| {
                    crate::stop::check()?;
                    let mut row = points.row(x0, y)?;
                    (x0..x1).try_for_each(|x| {
                        let (u, v) = row.next()?;
                        let (u, v) = (Fixed::from_raw(u), Fixed::from_raw(v));
                        if u < domain[0] || u > domain[1] || v < domain[2] || v > domain[3] {
                            return Ok(());
                        }
                        f(x, y, &[u, v])
                    })
                })
            }
            Kind::Gradient {
                geometry,
                domain,
                extend,
            } => {
                let Some(inverse) = Inverse::new(matrix)? else {
                    return Ok(());
                };
                // The points of the pixels are within those of the corners,
                // so that no pixel is an error if the corners are none.
                let corners = corners(&inverse, size)?;
                let shift = geometry.prepare(&corners)?;
                let segments = matches!(self.colors, Colors::Segments(_));
                let points = Points::new(&inverse);
                let mut axis = geometry.axis(&points, &corners);
                rows.clone().try_for_each(|y| {
                    crate::stop::check()?;
                    let mut row = points.row(x0, y)?;
                    axis.iter_mut().for_each(Axis::restart);
                    (x0..x1).try_for_each(|x| {
                        let point = row.next()?;
                        let covered = covers(x, y);
                        let place = match &mut axis {
                            // Each pixel leads to the next one.
                            Some(axis) => Some(axis.place(point)?),
                            None if covered => geometry.place(point, *extend, shift)?,
                            None => None,
                        };
                        let position = place.and_then(|place| place.position(*extend));
                        let Some(s) = position.filter(|_| covered) else {
                            return Ok(());
                        };
                        let t = if segments {
                            Fixed::from_raw(s as i64)
                        } else {
                            let span = i128::from(domain[1].raw()) - i128::from(domain[0].raw());
                            Fixed::from_wide(
                                i128::from(domain[0].raw()) + round_shift(span * i128::from(s), 32),
                            )?
                        };
                        f(x, y, &[t])
                    })
                })
            }
        }
    }
}

/// The points of the corners of a canvas of `size`; the inverse is affine,
/// so they bound the points of every pixel center. Checked before the CLI
/// writes any page.
fn corners(inverse: &Inverse, (width, height): (usize, usize)) -> Result<[UserPoint; 4]> {
    let (w, h) = (width.max(1) - 1, height.max(1) - 1);
    Ok([
        inverse.center(0, 0)?,
        inverse.center(w, 0)?,
        inverse.center(0, h)?,
        inverse.center(w, h)?,
    ])
}

/// The functions of a shading: one of `inputs` inputs to the `components`,
/// or an array of `components` functions of one output each.
fn functions(
    doc: &Document,
    object: &Object,
    inputs: usize,
    components: usize,
    cache: &mut function::Cache,
) -> Result<Vec<Arc<Function>>> {
    let check = |f: &Function, outputs: usize| {
        if f.inputs() != inputs || f.outputs() != outputs {
            Err(Error::new(
                "a shading Function does not have the inputs and outputs of the shading",
            ))
        } else {
            Ok(())
        }
    };
    match doc.resolve(object)? {
        Object::Array(items) => {
            if items.len() != components {
                return Err(malformed("Function array"));
            }
            items
                .iter()
                .map(|item| {
                    let f = Function::load_cached(doc, item, cache)?;
                    check(&f, 1)?;
                    Ok(f)
                })
                .collect()
        }
        _ => {
            let f = Function::load_cached(doc, object, cache)?;
            check(&f, components)?;
            Ok(vec![f])
        }
    }
}

/// The geometry of an axial or a radial shading.
enum Geometry {
    /// Golem's axial gradient (docs/adr/0033).
    Axial {
        origin: UserPoint,
        delta: UserPoint,
        length_squared: u128,
    },
    /// A radial gradient from a point of radius 0 in a circle of the same
    /// center (docs/adr/0033).
    Concentric { origin: UserPoint, radius: u128 },
    /// Two circles (ISO 32000-2 8.7.4.5.4).
    Radial {
        origin: UserPoint,
        delta: UserPoint,
        r0: i64,
        dr: i64,
    },
}

/// Where a point is on the axis of a gradient: its position from 0 to 1
/// in Q32, or before the start or after the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Before,
    At(u64),
    After,
}

impl Place {
    /// The position in Q32 from 0 to 1, after `Extend`; none if the place is
    /// not painted.
    fn position(self, extend: [bool; 2]) -> Option<u64> {
        match self {
            Place::Before => extend[0].then_some(0),
            Place::After => extend[1].then_some(ONE as u64),
            Place::At(s) => Some(s),
        }
    }
}

impl Geometry {
    fn load(doc: &Document, dict: &Dict, kind: i64) -> Result<Self> {
        let coords = numbers(doc, dict, "Coords")?;
        match (kind, coords.as_slice()) {
            (2, [x0, y0, x1, y1]) => {
                let dx = x1.checked_sub(*x0)?.raw();
                let dy = y1.checked_sub(*y0)?.raw();
                let length_squared = square(dx) + square(dy);
                if length_squared == 0 {
                    return Err(Error::new("degenerate axial shading"));
                }
                Ok(Geometry::Axial {
                    origin: (x0.raw(), y0.raw()),
                    delta: (dx, dy),
                    length_squared,
                })
            }
            (3, [x0, y0, r0, x1, y1, r1]) => {
                if *r0 < Fixed::ZERO || *r1 < Fixed::ZERO {
                    return Err(malformed("Coords"));
                }
                if x0 == x1 && y0 == y1 && *r0 == Fixed::ZERO && *r1 > Fixed::ZERO {
                    return Ok(Geometry::Concentric {
                        origin: (x0.raw(), y0.raw()),
                        radius: r1.raw() as u128,
                    });
                }
                Ok(Geometry::Radial {
                    origin: (x0.raw(), y0.raw()),
                    delta: (x1.checked_sub(*x0)?.raw(), y1.checked_sub(*y0)?.raw()),
                    r0: r0.raw(),
                    dr: r1.checked_sub(*r0)?.raw(),
                })
            }
            _ => Err(Error::new("unsupported shading Coords")),
        }
    }

    fn origin(&self) -> UserPoint {
        match *self {
            Geometry::Axial { origin, .. }
            | Geometry::Concentric { origin, .. }
            | Geometry::Radial { origin, .. } => origin,
        }
    }

    fn relative(&self, (x, y): UserPoint) -> Result<UserPoint> {
        let origin = self.origin();
        Ok((
            x.checked_sub(origin.0).ok_or_else(Error::overflow)?,
            y.checked_sub(origin.1).ok_or_else(Error::overflow)?,
        ))
    }

    /// The right shift of the numbers of a radial gradient that keeps
    /// them within 2^30 at every point within the corners, so that the
    /// quadratic of its parameter fits in i128.
    fn prepare(&self, corners: &[UserPoint; 4]) -> Result<u32> {
        let relative = corners
            .iter()
            .map(|&p| self.relative(p))
            .collect::<Result<Vec<_>>>()?;
        let Geometry::Radial {
            delta: (dx, dy),
            r0,
            dr,
            ..
        } = *self
        else {
            return Ok(0);
        };
        let largest = relative
            .iter()
            .flat_map(|&(x, y)| [x, y])
            .chain([dx, dy, r0, dr, r0.saturating_add(dr)])
            .map(i64::unsigned_abs)
            .max()
            .unwrap_or(0);
        Ok((u64::BITS - largest.leading_zeros()).saturating_sub(30))
    }

    /// The positions along the rows of an axial shading.
    fn axis(&self, points: &Points, corners: &[UserPoint; 4]) -> Option<Axis> {
        match *self {
            Geometry::Axial { origin, delta, .. } => Axis::new(points, corners, origin, delta),
            _ => None,
        }
    }

    /// Where a point is; none if no circle that is painted goes through it.
    fn place(&self, point: UserPoint, extend: [bool; 2], shift: u32) -> Result<Option<Place>> {
        let (x, y) = self.relative(point)?;
        Ok(Some(match *self {
            Geometry::Axial {
                delta: (dx, dy),
                length_squared,
                ..
            } => {
                let a = i128::from(x) * i128::from(dx);
                let b = i128::from(y) * i128::from(dy);
                // The positive sum may reach 2^127, so accumulate it
                // separately from the negative terms in unsigned units.
                let positive = a.max(0) as u128 + b.max(0) as u128;
                let negative = a.min(0).unsigned_abs() + b.min(0).unsigned_abs();
                if negative > positive {
                    Place::Before
                } else if positive - negative > length_squared {
                    Place::After
                } else {
                    Place::At(
                        ratio(positive - negative, length_squared).expect("unit position fits")
                            as u64,
                    )
                }
            }
            Geometry::Concentric { radius, .. } => {
                let distance = (square(x) + square(y)).isqrt();
                if distance > radius {
                    Place::After
                } else {
                    Place::At(ratio(distance, radius).expect("unit position fits") as u64)
                }
            }
            Geometry::Radial {
                delta: (dx, dy),
                r0,
                dr,
                ..
            } => {
                return Ok(radial(
                    [x, y, dx, dy, r0, dr].map(|v| shifted(v, shift)),
                    extend,
                ));
            }
        }))
    }
}

/// `v` shifted right with rounding.
fn shifted(v: i64, shift: u32) -> i128 {
    round_shift(i128::from(v), shift)
}

/// The place of a point `p` on two circles (ISO 32000-2 8.7.4.5.4): the
/// largest `s` of the circle of center `c0 + s (c1 − c0)` and radius
/// `r0 + s (r1 − r0)` through `p`, with a radius of 0 or more, and an `s`
/// from 0 to 1 or beyond as `Extend` allows. The numbers are within 2^30.
fn radial([px, py, cx, cy, r0, dr]: [i128; 6], extend: [bool; 2]) -> Option<Place> {
    // a s² − 2 b s + c = 0
    let a = cx * cx + cy * cy - dr * dr;
    let b = px * cx + py * cy + r0 * dr;
    let c = px * px + py * py - r0 * r0;
    // Each root as a numerator over a denominator, the larger first.
    let roots: Vec<(i128, i128)> = if a == 0 {
        if b == 0 {
            return None;
        }
        vec![(c, 2 * b)]
    } else {
        let disc = b * b - a * c;
        if disc < 0 {
            return None;
        }
        let root = (disc as u128).isqrt() as i128;
        if a > 0 {
            vec![(b + root, a), (b - root, a)]
        } else {
            vec![(b - root, a), (b + root, a)]
        }
    };
    roots.into_iter().find_map(|(n, d)| {
        let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
        // r0 + s dr ≥ 0
        if r0 * d + dr * n < 0 {
            return None;
        }
        if n < 0 {
            return extend[0].then_some(Place::Before);
        }
        if n > d {
            return extend[1].then_some(Place::After);
        }
        Some(Place::At(ratio(n as u128, d as u128)? as u64))
    })
}

fn square(v: i64) -> u128 {
    u128::from(v.unsigned_abs()).pow(2)
}

/// A segment of Golem's gradients (docs/adr/0033).
struct Segment {
    start: u64,
    end: u64,
    from: [Fixed; 4],
    to: [Fixed; 4],
    exponent: Fixed,
}

fn segment_components(segments: &[Segment], position: u64) -> Result<[Fixed; 4]> {
    let index = segments
        .partition_point(|segment| segment.end <= position)
        .min(segments.len() - 1);
    let segment = &segments[index];
    let weight = ratio(
        u128::from(position - segment.start),
        u128::from(segment.end - segment.start),
    )
    .expect("normalized segment position fits");
    // A function of exponent N weighs the position by its power
    // (docs/adr/0065); N 1 keeps it.
    let weight = if segment.exponent == Fixed::ONE {
        weight as i128
    } else {
        i128::from(math::pow(Fixed::from_raw(weight as i64), segment.exponent)?.raw())
    };
    Ok(segment.at(weight))
}

impl Segment {
    /// The components at a weight of the end, in Q32 from 0 to 1.
    fn at(&self, weight: i128) -> [Fixed; 4] {
        std::array::from_fn(|i| {
            let lo = i128::from(self.from[i].raw());
            let hi = i128::from(self.to[i].raw());
            Fixed::from_raw(round_shift(lo * (ONE as i128 - weight) + hi * weight, 32) as i64)
        })
    }

    /// The bounds of the components over the part of the segment within
    /// `positions`: they are monotone in the weight.
    fn bounds(&self, positions: Bounds) -> Option<[Bounds; 4]> {
        let (start, end) = (self.start as i64, self.end as i64);
        let part = positions.within(Fixed::from_raw(start), Fixed::from_raw(end))?;
        let length = (end - start) as u128;
        let linear = part.map(|position| {
            ratio((position.raw() - start) as u128, length)
                .and_then(|weight| i64::try_from(weight).ok())
                .map(Fixed::from_raw)
                .ok_or_else(Error::overflow)
        })?;
        let weights = if self.exponent == Fixed::ONE {
            linear
        } else {
            linear.pow(self.exponent)?.clamp(Fixed::ZERO, Fixed::ONE)
        };
        let [a, b] = [weights.lo, weights.hi].map(|weight| self.at(i128::from(weight.raw())));
        Some(std::array::from_fn(|i| Bounds::new(a[i], b[i])))
    }
}

/// The bounds of [`segment_components`] over a range of positions.
fn segment_bounds(segments: &[Segment], positions: Bounds) -> Option<[Bounds; 4]> {
    let last = segments.len() - 1;
    let index = |position: Fixed| {
        segments
            .partition_point(|segment| segment.end as i64 <= position.raw())
            .min(last)
    };
    segments[index(positions.lo)..=index(positions.hi)]
        .iter()
        .map(|segment| segment.bounds(positions))
        .reduce(|a, b| {
            let (a, b) = (a?, b?);
            Some(std::array::from_fn(|i| a[i].hull(b[i])))
        })
        .flatten()
}

/// The segments of a function of Golem's gradients: a type 2 function of
/// the unit domain, or a type 3 function of them that keeps their
/// positions (docs/adr/0033). Other functions are not segments.
fn segments(doc: &Document, object: &Object, components: usize) -> Result<Vec<Segment>> {
    if components > 4 {
        return Err(Error::new("not segments"));
    }
    let Object::Dict(dict) = doc.resolve(object)? else {
        return Err(Error::new("not segments"));
    };
    let kind = required(doc, &dict, "FunctionType")?;
    match kind.as_int() {
        Some(2) => Ok(vec![linear(doc, &dict, components, 0, ONE as u64)?]),
        Some(3) => {
            only_keys(
                &dict,
                &[
                    b"FunctionType",
                    b"Domain",
                    b"Bounds",
                    b"Encode",
                    b"Functions",
                ],
            )?;
            unit_domain(doc, &dict)?;
            let Object::Array(functions) = required(doc, &dict, "Functions")? else {
                return Err(Error::new("not segments"));
            };
            let bounds = numbers(doc, &dict, "Bounds")?;
            if functions.len() < 2
                || bounds.len() != functions.len() - 1
                || bounds.first() <= Some(&Fixed::ZERO)
                || bounds.last() >= Some(&Fixed::ONE)
                || bounds.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(Error::new("not segments"));
            }
            let encode = numbers(doc, &dict, "Encode")?;
            if encode.len() != functions.len() * 2
                || encode
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|pair| *pair != [Fixed::ZERO, Fixed::ONE])
            {
                return Err(Error::new("not segments"));
            }
            let bounds: Vec<_> = std::iter::once(0)
                .chain(bounds.into_iter().map(|v| v.raw() as u64))
                .chain(std::iter::once(ONE as u64))
                .collect();
            functions
                .iter()
                .zip(bounds.windows(2))
                .map(|(object, range)| {
                    let Object::Dict(function) = doc.resolve(object)? else {
                        return Err(Error::new("not segments"));
                    };
                    linear(doc, &function, components, range[0], range[1])
                })
                .collect()
        }
        _ => Err(Error::new("not segments")),
    }
}

fn linear(doc: &Document, dict: &Dict, components: usize, start: u64, end: u64) -> Result<Segment> {
    if required(doc, dict, "FunctionType")?.as_int() != Some(2) {
        return Err(Error::new("not segments"));
    }
    only_keys(dict, &[b"FunctionType", b"Domain", b"N", b"C0", b"C1"])?;
    unit_domain(doc, dict)?;
    let exponent = doc.number(&required(doc, dict, "N")?)?;
    let color = |key| -> Result<[Fixed; 4]> {
        let values = numbers(doc, dict, key)?;
        if values.len() != components
            || values
                .iter()
                .any(|v| !(Fixed::ZERO..=Fixed::ONE).contains(v))
        {
            return Err(Error::new("not segments"));
        }
        let mut result = [Fixed::ZERO; 4];
        result[..components].copy_from_slice(&values);
        Ok(result)
    };
    Ok(Segment {
        start,
        end,
        from: color("C0")?,
        to: color("C1")?,
        exponent,
    })
}

fn only_keys(dict: &Dict, keys: &[&[u8]]) -> Result<()> {
    if dict.keys().any(|key| !keys.contains(&key.as_slice())) {
        return Err(Error::new("not segments"));
    }
    Ok(())
}

fn unit_domain(doc: &Document, dict: &Dict) -> Result<()> {
    if numbers(doc, dict, "Domain")? != [Fixed::ZERO, Fixed::ONE] {
        return Err(Error::new("not segments"));
    }
    Ok(())
}

/// Invert the affine map of the pixel centers, keeping the determinant
/// unrounded. The quotient is the only rounding in each coordinate.
pub(super) struct Inverse {
    coefficients: [i128; 6],
    det: i128,
}

impl Inverse {
    pub(super) fn new(matrix: Matrix) -> Result<Option<Self>> {
        let coefficients = [matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f]
            .map(|value| i128::from(value.raw()));
        let [a, b, c, d, _, _] = coefficients;
        let det = (a * d).checked_sub(b * c).ok_or_else(Error::overflow)?;
        Ok((det != 0).then_some(Self { coefficients, det }))
    }

    /// The point of the center of pixel `(x, y)`.
    pub(super) fn center(&self, x: usize, y: usize) -> Result<UserPoint> {
        let [x, y] = [x, y].map(raw_center);
        self.point(x, y)
    }

    /// The point of a device point in Q32.
    pub(super) fn point(&self, x: i128, y: i128) -> Result<UserPoint> {
        let coordinate = |v: i128| -> Result<i64> {
            let raw = ratio(v.unsigned_abs(), self.det.unsigned_abs())
                .and_then(|value| i128::try_from(value).ok())
                .ok_or_else(Error::overflow)?;
            let raw = if (v < 0) != (self.det < 0) { -raw } else { raw };
            i64::try_from(raw).map_err(|_| Error::overflow())
        };
        let [u, v] = self.numerators(x, y);
        Ok((coordinate(u?)?, coordinate(v?)?))
    }

    /// The coordinates of the point of a device point in Q32, over the
    /// determinant.
    fn numerators(&self, x: i128, y: i128) -> [Result<i128>; 2] {
        let [a, b, c, d, e, f] = self.coefficients;
        [(d, c), (-b, -a)].map(|(by_x, by_y)| {
            by_x.checked_mul(x - e)
                .zip(by_y.checked_mul(y - f))
                .and_then(|(x, y)| x.checked_sub(y))
                .ok_or_else(Error::overflow)
        })
    }
}

/// The center of a pixel along an axis, in Q32.
fn raw_center(pixel: usize) -> i128 {
    pixel as i128 * ONE as i128 + (ONE / 2) as i128
}

/// A quotient in Q32.32, nearest with ties to even.
pub(super) fn ratio(numerator: u128, denominator: u128) -> Option<u128> {
    let (quotient, remainder) = divide(numerator, denominator)?;
    let half = remainder.cmp(&(denominator - remainder));
    quotient.checked_add(u128::from(
        half.is_gt() || (half.is_eq() && quotient % 2 == 1),
    ))
}

/// The quotient in Q32.32, rounded down, and the remainder. When shifting
/// the numerator would overflow, expand the remainder one bit at a time.
fn divide(numerator: u128, denominator: u128) -> Option<(u128, u128)> {
    if numerator <= u128::MAX >> 32 {
        let scaled = numerator << 32;
        let quotient = scaled / denominator;
        return Some((quotient, scaled - quotient * denominator));
    }
    let mut quotient = (numerator / denominator).checked_mul(ONE)?;
    let mut remainder = numerator % denominator;
    for bit in (0..32).rev() {
        if remainder >= denominator - remainder {
            remainder -= denominator - remainder;
            quotient |= 1 << bit;
        } else {
            remainder *= 2;
        }
    }
    Some((quotient, remainder))
}

#[cfg(test)]
mod tests;

/// A stand-in for the content without a drawing, which the tests of the
/// substitutions of ADR 0053 mark: a mesh shading, when they ask for it.
#[cfg(test)]
mod test_fallback {
    use crate::error::{Error, Result, UnsupportedFeature};
    use crate::fixed::Fixed;
    use crate::pdf::{Dict, Document, Object, mark};
    use std::borrow::Cow;

    thread_local! {
        /// Whether the meshes are marked as content without a drawing.
        pub(in crate::render) static MARK_MESHES: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }

    #[derive(Debug)]
    pub(in crate::render) struct MeshFallback {
        pub(in crate::render) feature: UnsupportedFeature,
        pub(in crate::render) bounds: Option<[Fixed; 4]>,
        pub(in crate::render) object: Option<u32>,
    }

    pub(in crate::render) fn mesh_fallback(
        doc: &Document,
        resources: &Dict,
        name: &[u8],
    ) -> Result<Option<MeshFallback>> {
        let shadings = match resources.get(b"Shading".as_slice()) {
            Some(Object::Dict(shadings)) => Cow::Borrowed(shadings),
            Some(entry) => match mark::value(doc, entry)? {
                Object::Dict(shadings) => Cow::Owned(shadings),
                Object::Null => return Ok(None),
                _ => return Err(mark::invalid("Shading resource dictionary")),
            },
            None => return Ok(None),
        };
        let Some(entry) = shadings.get(name) else {
            return Ok(None);
        };
        let (object, reference) = mark::resolve(doc, entry)?;
        let dict = match &object {
            Object::Stream(stream) => &stream.dict,
            Object::Dict(dict) => dict,
            _ => return Ok(None),
        };
        let Some(kind @ 4..=7) = mark::get(doc, dict, "ShadingType")?.and_then(|v| v.as_int())
        else {
            return Ok(None);
        };
        let object_number = reference.map(|r| r.num);
        let validated = (|| {
            let Object::Stream(stream) = object else {
                return Err(mark::invalid("mesh shading stream"));
            };
            let bounds = check_mesh(doc, resources, kind, &stream.dict)?;
            let bounds = if mark::data(doc, &stream)?.is_empty() {
                Some([Fixed::ZERO; 4])
            } else {
                bounds
            };
            Ok(Some(MeshFallback {
                feature: UnsupportedFeature::Mesh(kind),
                bounds,
                object: object_number,
            }))
        })();
        validated.map_err(|e| {
            if let Some(n) = object_number {
                e.at_object(n)
            } else {
                e
            }
        })
    }

    fn check_mesh(
        doc: &Document,
        resources: &Dict,
        kind: i64,
        dict: &Dict,
    ) -> Result<Option<[Fixed; 4]>> {
        for (key, valid) in [
            ("BitsPerCoordinate", &[1, 2, 4, 8, 12, 16, 24, 32][..]),
            ("BitsPerComponent", &[1, 2, 4, 8, 12, 16][..]),
        ] {
            if !mark::required(doc, dict, key)?
                .as_int()
                .is_some_and(|n| valid.contains(&n))
            {
                return Err(mark::invalid(key));
            }
        }
        if kind == 5 {
            if !matches!(
                mark::required(doc, dict, "VerticesPerRow")?.as_int(),
                Some(2..)
            ) {
                return Err(mark::invalid("VerticesPerRow"));
            }
        } else if !matches!(
            mark::required(doc, dict, "BitsPerFlag")?.as_int(),
            Some(2 | 4 | 8)
        ) {
            return Err(mark::invalid("BitsPerFlag"));
        }
        let space = mark::color(doc, resources, &mark::required(doc, dict, "ColorSpace")?)?;
        if let Some(background) = mark::get(doc, dict, "Background")?
            && mark::numbers(doc, &background, "Background")?.len() != space.components
        {
            return Err(mark::invalid("Background"));
        }
        if let Some(alias) = mark::get(doc, dict, "AntiAlias")?
            && !matches!(alias, Object::Bool(_))
        {
            return Err(mark::invalid("AntiAlias"));
        }
        let parametric = mark::get(doc, dict, "Function")?;
        let color_parameters = match parametric {
            Some(function) if !space.indexed => {
                if let Object::Array(functions) = function {
                    if functions.len() != space.components {
                        return Err(mark::invalid("shading Function array"));
                    }
                    for function in &functions {
                        mark::function(doc, function, 1, 1)?;
                    }
                } else {
                    mark::function(doc, &function, 1, space.components)?;
                }
                1
            }
            Some(_) => return Err(mark::invalid("Function in Indexed shading")),
            None => space.components,
        };
        if mark::numbers(doc, &mark::required(doc, dict, "Decode")?, "Decode")?.len()
            != 4 + 2 * color_parameters
        {
            return Err(mark::invalid("shading Decode"));
        }
        if kind == 5 {
            let field = |key| {
                mark::required(doc, dict, key)?
                    .as_int()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| mark::invalid(key))
            };
            let bits =
                2 * field("BitsPerCoordinate")? + color_parameters * field("BitsPerComponent")?;
            let bytes = field("VerticesPerRow")?
                .checked_mul(bits.div_ceil(8))
                .ok_or_else(Error::overflow)?;
            if bytes > crate::pdf::MAX_STREAM_BYTES {
                return Err(crate::flate::too_large(crate::pdf::MAX_STREAM_BYTES));
            }
        }
        let Some(bounds) = mark::get(doc, dict, "BBox")? else {
            return Ok(None);
        };
        let bounds: [Fixed; 4] = mark::numbers(doc, &bounds, "BBox")?
            .try_into()
            .map_err(|_| mark::invalid("shading BBox"))?;
        if bounds[0] > bounds[2] || bounds[1] > bounds[3] {
            return Err(mark::invalid("shading BBox"));
        }
        Ok(Some(bounds))
    }
}
