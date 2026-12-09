//! Golem's axial and concentric shadings (docs/adr/0033).

use super::Renderer;
use crate::color::{ColorSpace, Device, Rendering};
use crate::error::{Error, Result, UnsupportedFeature};
use crate::fixed::{Fixed, Matrix, math, round_shift};
use crate::pdf::{Dict, Document, Object, mark};
use std::borrow::Cow;

const ONE: u128 = 1 << 32;
type UserPoint = (i64, i64);

#[derive(Debug)]
pub(super) struct MeshFallback {
    pub(super) feature: UnsupportedFeature,
    pub(super) bounds: Option<[Fixed; 4]>,
    pub(super) object: Option<u32>,
}

pub(super) fn mesh_fallback(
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
    let Some(kind @ 4..=7) = mark::get(doc, dict, "ShadingType")?.and_then(|v| v.as_int()) else {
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
        let bits = 2 * field("BitsPerCoordinate")? + color_parameters * field("BitsPerComponent")?;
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

impl Renderer<'_> {
    pub(super) fn shade(&mut self, name: &[u8]) -> Result<()> {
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
        let gradient = Gradient::load(self.doc, object, self.state.rendering)?;
        let Some(inverse) = Inverse::new(self.state.ctm)? else {
            return Ok(());
        };

        // The inverse is affine, so the corners bound the coordinates of
        // every pixel center. Check before the CLI writes any page.
        for x in [0, self.width - 1] {
            for y in [0, self.height - 1] {
                gradient.geometry.relative(inverse.center(x, y)?)?;
            }
        }
        if !self.paints() {
            return Ok(());
        }
        let clip = self.state.clip.map(|i| self.clips.get(i));
        let bounds = match clip {
            Some(clip) => clip.bounds(),
            None => Some((0, 0, self.width, self.height)),
        };
        if let Some((x0, y0, x1, y1)) = bounds {
            for y in y0..y1 {
                for x in x0..x1 {
                    let coverage = clip.map_or(255, |clip| clip.value(x, y));
                    if coverage > 0 {
                        let point = inverse.center(x, y)?;
                        self.canvas
                            .paint_pixel(x, y, coverage, gradient.rgb(point)?);
                    }
                }
            }
        }
        Ok(())
    }
}

struct Gradient {
    geometry: Geometry,
    space: Device,
    /// The RGB profile of an ICCBased space, with the rendering of the
    /// state (docs/adr/0066).
    profile: Option<(ColorSpace, Rendering)>,
    segments: Vec<Segment>,
}

impl Gradient {
    fn load(doc: &Document, object: &Object, rendering: Rendering) -> Result<Self> {
        let Object::Dict(dict) = doc.resolve(object)? else {
            return Err(Error::new("shading is not a dictionary"));
        };
        only_keys(
            &dict,
            &[
                b"ShadingType",
                b"ColorSpace",
                b"Coords",
                b"Domain",
                b"Function",
                b"Extend",
            ],
        )?;
        if dict.contains_key(b"Domain".as_slice()) {
            unit_domain(doc, &dict)?;
        }
        let extend = array(doc, &dict, "Extend")?;
        match extend.as_slice() {
            [lo, hi]
                if doc.resolve(lo)? == Object::Bool(true)
                    && doc.resolve(hi)? == Object::Bool(true) => {}
            _ => return Err(Error::new("unsupported shading Extend")),
        }
        let space = required(doc, &dict, "ColorSpace")?;
        let (space, profile) = match space.as_name() {
            Some(b"DeviceCMYK") => (Device::Cmyk, None),
            _ => match ColorSpace::load(doc, &space)? {
                ColorSpace::Device(Device::Rgb) => (Device::Rgb, None),
                icc @ ColorSpace::Icc(_) if icc.components() == 3 => {
                    (Device::Rgb, Some((icc, rendering)))
                }
                _ => return Err(Error::new("unsupported shading ColorSpace")),
            },
        };
        Ok(Self {
            geometry: Geometry::load(doc, &dict)?,
            segments: segments(doc, &required(doc, &dict, "Function")?, space.components())?,
            space,
            profile,
        })
    }

    fn rgb(&self, point: UserPoint) -> Result<[u8; 3]> {
        let position = self.geometry.position(point)?;
        let index = self
            .segments
            .partition_point(|segment| segment.end <= position)
            .min(self.segments.len() - 1);
        let segment = &self.segments[index];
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
        let components: [Fixed; 4] = std::array::from_fn(|i| {
            let lo = i128::from(segment.from[i].raw());
            let hi = i128::from(segment.to[i].raw());
            Fixed::from_raw(round_shift(lo * (ONE as i128 - weight) + hi * weight, 32) as i64)
        });
        match &self.profile {
            Some((profile, rendering)) => profile.rgb_with(&components[..3], *rendering),
            None => Ok(self.space.rgb(&components)),
        }
    }
}

struct Geometry {
    origin: UserPoint,
    kind: GeometryKind,
}

enum GeometryKind {
    Axial {
        delta: UserPoint,
        length_squared: u128,
    },
    Radial {
        radius: u128,
    },
}

impl Geometry {
    fn load(doc: &Document, dict: &Dict) -> Result<Self> {
        let kind = required(doc, dict, "ShadingType")?;
        if !matches!(kind.as_int(), Some(2 | 3)) {
            return Err(unsupported("ShadingType", &kind));
        }
        let coords = numbers(doc, dict, "Coords")?;
        let (origin, kind) = match (kind.as_int(), coords.as_slice()) {
            (Some(2), [x0, y0, x1, y1]) => {
                let dx = x1.checked_sub(*x0)?.raw();
                let dy = y1.checked_sub(*y0)?.raw();
                let length_squared = square(dx) + square(dy);
                if length_squared == 0 {
                    return Err(Error::new("degenerate axial shading"));
                }
                (
                    (x0.raw(), y0.raw()),
                    GeometryKind::Axial {
                        delta: (dx, dy),
                        length_squared,
                    },
                )
            }
            (Some(3), [x0, y0, r0, x1, y1, r1])
                if x0 == x1 && y0 == y1 && *r0 == Fixed::ZERO && *r1 > Fixed::ZERO =>
            {
                (
                    (x0.raw(), y0.raw()),
                    GeometryKind::Radial {
                        radius: r1.raw() as u128,
                    },
                )
            }
            _ => return Err(Error::new("unsupported shading Coords")),
        };
        Ok(Self { origin, kind })
    }

    fn relative(&self, (x, y): UserPoint) -> Result<UserPoint> {
        Ok((
            x.checked_sub(self.origin.0).ok_or_else(Error::overflow)?,
            y.checked_sub(self.origin.1).ok_or_else(Error::overflow)?,
        ))
    }

    fn position(&self, point: UserPoint) -> Result<u64> {
        let (x, y) = self.relative(point)?;
        let (distance, extent) = match self.kind {
            GeometryKind::Axial {
                delta: (dx, dy),
                length_squared,
            } => {
                let a = i128::from(x) * i128::from(dx);
                let b = i128::from(y) * i128::from(dy);
                // The positive sum may reach 2^127, so accumulate it
                // separately from the negative terms in unsigned units.
                let positive = a.max(0) as u128 + b.max(0) as u128;
                let negative = a.min(0).unsigned_abs() + b.min(0).unsigned_abs();
                (positive.saturating_sub(negative), length_squared)
            }
            GeometryKind::Radial { radius } => ((square(x) + square(y)).isqrt(), radius),
        };
        Ok(ratio(distance.min(extent), extent).expect("unit position fits") as u64)
    }
}

fn square(v: i64) -> u128 {
    u128::from(v.unsigned_abs()).pow(2)
}

struct Segment {
    start: u64,
    end: u64,
    from: [Fixed; 4],
    to: [Fixed; 4],
    exponent: Fixed,
}

fn segments(doc: &Document, object: &Object, components: usize) -> Result<Vec<Segment>> {
    let Object::Dict(dict) = object else {
        return Err(Error::new("shading Function is not a dictionary"));
    };
    let kind = required(doc, dict, "FunctionType")?;
    match kind.as_int() {
        Some(2) => Ok(vec![linear(doc, dict, components, 0, ONE as u64)?]),
        Some(3) => {
            only_keys(
                dict,
                &[
                    b"FunctionType",
                    b"Domain",
                    b"Bounds",
                    b"Encode",
                    b"Functions",
                ],
            )?;
            unit_domain(doc, dict)?;
            let functions = array(doc, dict, "Functions")?;
            let bounds = numbers(doc, dict, "Bounds")?;
            if functions.len() < 2
                || bounds.len() != functions.len() - 1
                || bounds.first() <= Some(&Fixed::ZERO)
                || bounds.last() >= Some(&Fixed::ONE)
                || bounds.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(Error::new("invalid shading Bounds"));
            }
            let encode = numbers(doc, dict, "Encode")?;
            if encode.len() != functions.len() * 2
                || encode
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|pair| *pair != [Fixed::ZERO, Fixed::ONE])
            {
                return Err(Error::new("unsupported shading Encode"));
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
                        return Err(Error::new("shading Function is not a dictionary"));
                    };
                    linear(doc, &function, components, range[0], range[1])
                })
                .collect()
        }
        _ => Err(unsupported("FunctionType", &kind)),
    }
}

fn linear(doc: &Document, dict: &Dict, components: usize, start: u64, end: u64) -> Result<Segment> {
    let kind = required(doc, dict, "FunctionType")?;
    if kind.as_int() != Some(2) {
        return Err(unsupported("FunctionType", &kind));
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
            return Err(Error::new(format!("invalid shading {key}")));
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

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

fn only_keys(dict: &Dict, keys: &[&[u8]]) -> Result<()> {
    if let Some(key) = dict.keys().find(|key| !keys.contains(&key.as_slice())) {
        return Err(Error::new(format!(
            "unsupported shading key {}",
            String::from_utf8_lossy(key)
        )));
    }
    Ok(())
}

fn required(doc: &Document, dict: &Dict, key: &str) -> Result<Object> {
    doc.get(dict, key)?
        .ok_or_else(|| Error::new(format!("shading without {key}")))
}

fn array(doc: &Document, dict: &Dict, key: &str) -> Result<Vec<Object>> {
    match required(doc, dict, key)? {
        Object::Array(values) => Ok(values),
        other => Err(unsupported(key, &other)),
    }
}

fn numbers(doc: &Document, dict: &Dict, key: &str) -> Result<Vec<Fixed>> {
    array(doc, dict, key)?
        .iter()
        .map(|v| doc.number(v))
        .collect()
}

fn unit_domain(doc: &Document, dict: &Dict) -> Result<()> {
    if numbers(doc, dict, "Domain")? != [Fixed::ZERO, Fixed::ONE] {
        return Err(Error::new("unsupported shading Domain"));
    }
    Ok(())
}

/// Invert the affine map of the pixel centers, keeping the determinant
/// unrounded. The quotient is the only rounding in each coordinate.
struct Inverse {
    coefficients: [i128; 6],
    det: i128,
}

impl Inverse {
    fn new(matrix: Matrix) -> Result<Option<Self>> {
        let coefficients = [matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f]
            .map(|value| i128::from(value.raw()));
        let [a, b, c, d, _, _] = coefficients;
        let det = (a * d).checked_sub(b * c).ok_or_else(Error::overflow)?;
        Ok((det != 0).then_some(Self { coefficients, det }))
    }

    fn center(&self, x: usize, y: usize) -> Result<UserPoint> {
        let [a, b, c, d, e, f] = self.coefficients;
        let raw_center = |pixel| (pixel as i128) * ONE as i128 + ((ONE / 2) as i128);
        let dx = raw_center(x) - e;
        let dy = raw_center(y) - f;
        let determinant = |a: i128, b: i128| -> Result<i128> {
            a.checked_mul(dx)
                .zip(b.checked_mul(dy))
                .and_then(|(x, y)| x.checked_sub(y))
                .ok_or_else(Error::overflow)
        };
        let coordinate = |v: i128| -> Result<i64> {
            let raw = ratio(v.unsigned_abs(), self.det.unsigned_abs())
                .and_then(|value| i128::try_from(value).ok())
                .ok_or_else(Error::overflow)?;
            let raw = if (v < 0) != (self.det < 0) { -raw } else { raw };
            i64::try_from(raw).map_err(|_| Error::overflow())
        };
        Ok((
            coordinate(determinant(d, c)?)?,
            coordinate(determinant(-b, -a)?)?,
        ))
    }
}

/// A quotient in Q32.32, nearest with ties to even. When shifting the
/// numerator would overflow, expand the remainder one bit at a time.
fn ratio(numerator: u128, denominator: u128) -> Option<u128> {
    let (quotient, remainder) = if numerator <= u128::MAX >> 32 {
        let scaled = numerator << 32;
        (scaled / denominator, scaled % denominator)
    } else {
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
        (quotient, remainder)
    };
    let half = remainder.cmp(&(denominator - remainder));
    quotient.checked_add(u128::from(
        half.is_gt() || (half.is_eq() && quotient % 2 == 1),
    ))
}
