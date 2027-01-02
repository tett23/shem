//! The mesh shadings: free-form and lattice-form triangles, Coons and
//! tensor-product patches (ISO 32000-2 8.7.4.5.5 to 8.7.4.5.8,
//! docs/adr/0072).
//!
//! A triangle paints the pixels whose centers it holds, with the values of
//! its vertices weighed by the barycentric coordinates of the center. A
//! patch is split into small quadrilaterals of two triangles each.

use super::shading::ratio;
use crate::error::{Error, Result};
use crate::fixed::bounds::Bounds;
use crate::fixed::{Fixed, Matrix, div_round, round_shift};
use crate::pdf::{Document, Stream};

/// The most vertices and patches of a mesh.
pub(super) const MAX_ELEMENTS: usize = 1 << 20;
/// The most levels of the division of a patch.
const MAX_DEPTH: u32 = 8;
/// The fraction bits of the device coordinates of a mesh.
const FRACTION: u32 = 16;
const HALF: i64 = 1 << (FRACTION - 1);
/// The coordinates of a mesh in device space are within 2^30 pixels, so
/// that the products of the edges fit in i128.
const REACH: i64 = 1 << (30 + FRACTION);

/// Paints the pixel `(x, y)` with the values of the shading there.
pub(super) type PaintPixel<'a> = dyn FnMut(usize, usize, &[Fixed]) -> Result<()> + 'a;

fn too_complex() -> Error {
    Error::new("shading too complex")
}

fn malformed(what: &str) -> Error {
    Error::new(format!("malformed mesh shading: {what}"))
}

pub(super) struct Mesh {
    kind: i64,
    data: Vec<u8>,
    coordinate_bits: u32,
    component_bits: u32,
    flag_bits: u32,
    per_row: usize,
    /// The ranges of x, y and each value.
    decode: Vec<[Fixed; 2]>,
}

/// A vertex in device space, in units of 2^-16 pixel, with its values.
#[derive(Clone, Debug)]
struct Vertex {
    x: i64,
    y: i64,
    values: Vec<Fixed>,
}

/// A point of shading space.
type Point = (Fixed, Fixed);

/// Reads numbers of a few bits each, from the most significant bit.
struct Bits<'a> {
    data: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn remaining(&self) -> usize {
        self.data.len() * 8 - self.position
    }

    fn read(&mut self, bits: u32) -> u64 {
        (0..bits).fold(0, |value, _| {
            let byte = self.data[self.position / 8];
            let bit = (byte >> (7 - self.position % 8)) & 1;
            self.position += 1;
            (value << 1) | u64::from(bit)
        })
    }

    fn align(&mut self) {
        self.position = self.position.div_ceil(8) * 8;
    }
}

impl Mesh {
    /// The number of the type, from 4 to 7.
    pub(super) fn kind(&self) -> i64 {
        self.kind
    }

    /// Reads the entries of a mesh shading of `kind` whose points have
    /// `parameters` values, and its data.
    pub(super) fn load(
        doc: &Document,
        stream: &Stream,
        kind: i64,
        parameters: usize,
    ) -> Result<Mesh> {
        let dict = &stream.dict;
        let int = |key: &str| -> Result<Option<i64>> {
            match doc.get(dict, key)? {
                None => Ok(None),
                Some(v) => v
                    .as_int()
                    .map(Some)
                    .ok_or_else(|| Error::new(format!("invalid shading {key}"))),
            }
        };
        let bits = |key: &str, valid: &[i64]| -> Result<u32> {
            match int(key)? {
                Some(n) if valid.contains(&n) => Ok(n as u32),
                Some(_) => Err(Error::new(format!("invalid shading {key}"))),
                None => Err(Error::new(format!("shading without {key}"))),
            }
        };
        let coordinate_bits = bits("BitsPerCoordinate", &[1, 2, 4, 8, 12, 16, 24, 32])?;
        let component_bits = bits("BitsPerComponent", &[1, 2, 4, 8, 12, 16])?;
        let (flag_bits, per_row) = if kind == 5 {
            let per_row = match int("VerticesPerRow")? {
                Some(n @ 2..) => usize::try_from(n).map_err(|_| Error::overflow())?,
                Some(_) => return Err(Error::new("invalid shading VerticesPerRow")),
                None => return Err(Error::new("shading without VerticesPerRow")),
            };
            (0, per_row)
        } else {
            (bits("BitsPerFlag", &[2, 4, 8])?, 0)
        };
        let decode = match doc.get(dict, "Decode")? {
            Some(crate::pdf::Object::Array(values)) => values
                .iter()
                .map(|v| doc.number(v))
                .collect::<Result<Vec<_>>>()?,
            _ => return Err(Error::new("shading without Decode")),
        };
        if decode.len() != 4 + 2 * parameters {
            return Err(Error::new("invalid shading Decode"));
        }
        let decode = decode.as_chunks::<2>().0.to_vec();
        Ok(Mesh {
            kind,
            data: doc.stream_data(stream)?,
            coordinate_bits,
            component_bits,
            flag_bits,
            per_row,
            decode,
        })
    }

    /// The range of each value over the mesh: that of `Decode`, and the
    /// rounding of the weights of a triangle, whose sum is 1 but whose first
    /// may be a unit below 0.
    pub(super) fn value_ranges(&self) -> Option<Vec<Bounds>> {
        self.decode[2..]
            .iter()
            .map(|&[a, b]| {
                let range = Bounds::new(a, b);
                let span = range.hi.raw().abs_diff(range.lo.raw());
                range.widen((span >> 32) as i64 + 2)
            })
            .collect()
    }

    /// `low + raw × (high − low) / (2^bits − 1)`.
    fn decoded(raw: u64, bits: u32, [low, high]: [Fixed; 2]) -> Result<Fixed> {
        let max = (1i128 << bits) - 1;
        let span = i128::from(high.raw()) - i128::from(low.raw());
        Fixed::from_wide(i128::from(low.raw()) + div_round(i128::from(raw) * span, max))
    }

    fn point(&self, bits: &mut Bits) -> Result<Point> {
        let x = Self::decoded(
            bits.read(self.coordinate_bits),
            self.coordinate_bits,
            self.decode[0],
        )?;
        let y = Self::decoded(
            bits.read(self.coordinate_bits),
            self.coordinate_bits,
            self.decode[1],
        )?;
        Ok((x, y))
    }

    fn values(&self, bits: &mut Bits) -> Result<Vec<Fixed>> {
        self.decode[2..]
            .iter()
            .map(|&range| Self::decoded(bits.read(self.component_bits), self.component_bits, range))
            .collect()
    }

    fn vertex_bits(&self) -> usize {
        2 * self.coordinate_bits as usize + (self.decode.len() - 2) * self.component_bits as usize
    }

    /// Paints the mesh placed by `matrix` on the pixels of `bounds`, in the
    /// order of the stream, calling `paint(x, y, values)`. The whole
    /// stream is read whatever the bounds, so that its errors and its size
    /// are found without painting.
    pub(super) fn paint(
        &self,
        matrix: Matrix,
        bounds: (usize, usize, usize, usize),
        paint: &mut PaintPixel<'_>,
    ) -> Result<()> {
        let mut raster = Raster {
            bounds,
            paint,
            values: vec![Fixed::ZERO; self.decode.len() - 2],
        };
        let device = |(x, y): Point, values: Vec<Fixed>| -> Result<Vertex> {
            let (x, y) = to_device(&matrix, x, y)?;
            Ok(Vertex { x, y, values })
        };
        let mut bits = Bits {
            data: &self.data,
            position: 0,
        };
        let mut count = 0usize;
        let mut counted = || {
            count += 1;
            if count > MAX_ELEMENTS {
                Err(too_complex())
            } else {
                Ok(())
            }
        };
        match self.kind {
            4 => {
                let needed = self.flag_bits as usize + self.vertex_bits();
                let mut pending: Vec<Vertex> = Vec::new();
                let mut last: Option<[Vertex; 3]> = None;
                while bits.remaining() >= needed {
                    counted()?;
                    let flag = bits.read(self.flag_bits);
                    let point = self.point(&mut bits)?;
                    let vertex = device(point, self.values(&mut bits)?)?;
                    bits.align();
                    let triangle = if !pending.is_empty() {
                        pending.push(vertex);
                        if pending.len() < 3 {
                            continue;
                        }
                        let [a, b, c]: [Vertex; 3] =
                            std::mem::take(&mut pending).try_into().expect("three");
                        [a, b, c]
                    } else {
                        match (flag, &last) {
                            (0, _) => {
                                pending.push(vertex);
                                continue;
                            }
                            (1, Some([_, b, c])) => [b.clone(), c.clone(), vertex],
                            (2, Some([a, _, c])) => [a.clone(), c.clone(), vertex],
                            (1 | 2, None) => return Err(malformed("a flag without a triangle")),
                            _ => return Err(malformed("a flag beyond 2")),
                        }
                    };
                    raster.triangle([&triangle[0], &triangle[1], &triangle[2]])?;
                    last = Some(triangle);
                }
                Ok(())
            }
            5 => {
                let needed = self.vertex_bits();
                let mut previous: Vec<Vertex> = Vec::new();
                let mut row: Vec<Vertex> = Vec::with_capacity(self.per_row.min(1 << 16));
                while bits.remaining() >= needed {
                    counted()?;
                    let point = self.point(&mut bits)?;
                    row.push(device(point, self.values(&mut bits)?)?);
                    if row.len() < self.per_row {
                        continue;
                    }
                    if !previous.is_empty() {
                        for j in 0..self.per_row - 1 {
                            let (a, b) = (&previous[j], &previous[j + 1]);
                            let (c, d) = (&row[j], &row[j + 1]);
                            raster.triangle([a, b, c])?;
                            raster.triangle([b, d, c])?;
                        }
                    }
                    previous =
                        std::mem::replace(&mut row, Vec::with_capacity(self.per_row.min(1 << 16)));
                }
                Ok(())
            }
            _ => {
                let tensor = self.kind == 7;
                let points = if tensor { 16 } else { 12 };
                let needed = |flag: u64| {
                    let shared = if flag == 0 { 0 } else { 4 };
                    let colors = if flag == 0 { 4 } else { 2 };
                    self.flag_bits as usize
                        + (points - shared) * 2 * self.coordinate_bits as usize
                        + colors * (self.decode.len() - 2) * self.component_bits as usize
                };
                let mut last: Option<Patch> = None;
                while bits.remaining() >= needed(1) {
                    let flag = bits.read(self.flag_bits);
                    if flag > 3 {
                        return Err(malformed("a flag beyond 3"));
                    }
                    if bits.remaining() + (self.flag_bits as usize) < needed(flag) {
                        break;
                    }
                    counted()?;
                    let patch = self.patch(&mut bits, flag, last.as_ref(), tensor)?;
                    raster.patch(&patch, &matrix)?;
                    last = Some(patch);
                }
                Ok(())
            }
        }
    }

    /// Reads a patch of flag `flag` after `last`.
    fn patch(
        &self,
        bits: &mut Bits,
        flag: u64,
        last: Option<&Patch>,
        tensor: bool,
    ) -> Result<Patch> {
        // The places of the boundary points in the order of the stream,
        // from p00 along the four edges, and of the interior points.
        const BOUNDARY: [(usize, usize); 12] = [
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 3),
            (2, 3),
            (3, 3),
            (3, 2),
            (3, 1),
            (3, 0),
            (2, 0),
            (1, 0),
        ];
        const INTERIOR: [(usize, usize); 4] = [(1, 1), (1, 2), (2, 2), (2, 1)];
        let mut p = [[(Fixed::ZERO, Fixed::ZERO); 4]; 4];
        // The colors c00, c03, c33, c30.
        let mut c: [Vec<Fixed>; 4] = Default::default();
        let first = if flag == 0 {
            0
        } else {
            let last = last.ok_or_else(|| malformed("a flag without a patch"))?;
            let (edge, colors): ([(usize, usize); 4], [usize; 2]) = match flag {
                1 => ([(0, 3), (1, 3), (2, 3), (3, 3)], [1, 2]),
                2 => ([(3, 3), (3, 2), (3, 1), (3, 0)], [2, 3]),
                _ => ([(3, 0), (2, 0), (1, 0), (0, 0)], [3, 0]),
            };
            for (k, &(i, j)) in edge.iter().enumerate() {
                p[0][k] = last.points[i][j];
            }
            c[0] = last.colors[colors[0]].clone();
            c[1] = last.colors[colors[1]].clone();
            4
        };
        for &(i, j) in &BOUNDARY[first..] {
            p[i][j] = self.point(bits)?;
        }
        if tensor {
            for &(i, j) in &INTERIOR {
                p[i][j] = self.point(bits)?;
            }
        }
        for color in c.iter_mut().skip(if flag == 0 { 0 } else { 2 }) {
            *color = self.values(bits)?;
        }
        if !tensor {
            // The interior points of a Coons patch (ISO 32000-2 8.7.4.5.8).
            let boundary = p;
            let interior = |q: [[(usize, usize); 2]; 4]| -> Result<Point> {
                let coordinate = |pick: fn(&Point) -> Fixed| -> Result<Fixed> {
                    let v = |(i, j): (usize, usize)| i128::from(pick(&boundary[i][j]).raw());
                    let sum = -4 * v(q[0][0]) - v(q[0][1]) + 6 * (v(q[1][0]) + v(q[1][1]))
                        - 2 * (v(q[2][0]) + v(q[2][1]))
                        + 3 * (v(q[3][0]) + v(q[3][1]));
                    Fixed::from_wide(div_round(sum, 9))
                };
                Ok((coordinate(|p| p.0)?, coordinate(|p| p.1)?))
            };
            p[1][1] = interior([
                [(0, 0), (3, 3)],
                [(0, 1), (1, 0)],
                [(0, 3), (3, 0)],
                [(1, 3), (3, 1)],
            ])?;
            p[1][2] = interior([
                [(0, 3), (3, 0)],
                [(0, 2), (1, 3)],
                [(0, 0), (3, 3)],
                [(3, 2), (1, 0)],
            ])?;
            p[2][1] = interior([
                [(3, 0), (0, 3)],
                [(2, 0), (3, 1)],
                [(0, 0), (3, 3)],
                [(0, 1), (2, 3)],
            ])?;
            p[2][2] = interior([
                [(3, 3), (0, 0)],
                [(3, 2), (2, 3)],
                [(0, 3), (3, 0)],
                [(2, 0), (0, 2)],
            ])?;
        }
        let [c00, c03, c33, c30] = c;
        Ok(Patch {
            points: p,
            colors: [c00, c03, c33, c30],
        })
    }
}

/// A tensor-product patch: `points[i][j]` weighs `B_i(u) B_j(v)`; the
/// colors of the corners (u, v) = (0, 0), (0, 1), (1, 1) and (1, 0).
struct Patch {
    points: [[Point; 4]; 4],
    colors: [Vec<Fixed>; 4],
}

/// The point of device space, in units of 2^-16 pixel, of a point.
fn to_device(m: &Matrix, x: Fixed, y: Fixed) -> Result<(i64, i64)> {
    let wide = |a: Fixed, b: Fixed| i128::from(a.raw()) * i128::from(b.raw());
    let coordinate = |p: Fixed, q: Fixed, t: Fixed| -> Result<i64> {
        let sum = wide(p, x)
            .checked_add(wide(q, y))
            .and_then(|s| s.checked_add(i128::from(t.raw()) << 32))
            .ok_or_else(Error::overflow)?;
        let v = round_shift(sum, 64 - FRACTION);
        if v.abs() > i128::from(REACH) {
            return Err(Error::overflow());
        }
        Ok(v as i64)
    };
    Ok((coordinate(m.a, m.c, m.e)?, coordinate(m.b, m.d, m.f)?))
}

/// Paints triangles on the pixels of the bounds.
struct Raster<'p> {
    bounds: (usize, usize, usize, usize),
    paint: &'p mut PaintPixel<'p>,
    values: Vec<Fixed>,
}

impl Raster<'_> {
    /// Paints the pixels whose centers a triangle holds. A center on an
    /// edge belongs to the triangle on one side of it: the edges of a
    /// mesh that two triangles share paint each center once.
    fn triangle(&mut self, [v0, v1, v2]: [&Vertex; 3]) -> Result<()> {
        let (x0, y0, x1, y1) = self.bounds;
        if x0 >= x1 || y0 >= y1 {
            return Ok(());
        }
        let cross = |a: &Vertex, b: &Vertex, (px, py): (i64, i64)| -> i128 {
            i128::from(b.x - a.x) * i128::from(py - a.y)
                - i128::from(b.y - a.y) * i128::from(px - a.x)
        };
        let area = cross(v0, v1, (v2.x, v2.y));
        if area == 0 {
            return Ok(());
        }
        let (v1, v2, area) = if area < 0 {
            (v2, v1, -area)
        } else {
            (v1, v2, area)
        };
        // Whether a center on the edge from a to b, with the triangle on
        // its left, belongs to the triangle.
        let owns = |a: &Vertex, b: &Vertex| {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            dy > 0 || (dy == 0 && dx < 0)
        };
        let edges = [
            (v1, v2, owns(v1, v2)),
            (v2, v0, owns(v2, v0)),
            (v0, v1, owns(v0, v1)),
        ];
        let lo_x = v0.x.min(v1.x).min(v2.x);
        let hi_x = v0.x.max(v1.x).max(v2.x);
        let lo_y = v0.y.min(v1.y).min(v2.y);
        let hi_y = v0.y.max(v1.y).max(v2.y);
        // The pixels whose centers are within the box of the triangle.
        let first = |lo: i64| {
            (lo - HALF).div_euclid(1 << FRACTION)
                + i64::from((lo - HALF).rem_euclid(1 << FRACTION) != 0)
        };
        let last = |hi: i64| (hi - HALF).div_euclid(1 << FRACTION);
        let clamp = |v: i64, lo: usize, hi: usize| v.clamp(lo as i64, hi as i64) as usize;
        let (px0, px1) = (clamp(first(lo_x), x0, x1), clamp(last(hi_x) + 1, x0, x1));
        let (py0, py1) = (clamp(first(lo_y), y0, y1), clamp(last(hi_y) + 1, y0, y1));
        for py in py0..py1 {
            crate::stop::check()?;
            let cy = ((py as i64) << FRACTION) + HALF;
            for px in px0..px1 {
                let center = (((px as i64) << FRACTION) + HALF, cy);
                let weights = edges.map(|(a, b, owned)| {
                    let w = cross(a, b, center);
                    (w > 0 || (w == 0 && owned)).then_some(w)
                });
                let [Some(_), Some(w1), Some(w2)] = weights else {
                    continue;
                };
                // The weights of v1 and v2 in Q32; that of v0 completes
                // them to 1, so that equal values interpolate to
                // themselves.
                let weight = |w: i128| ratio(w as u128, area as u128).map(|v| v as i128);
                let (Some(l1), Some(l2)) = (weight(w1), weight(w2)) else {
                    return Err(Error::overflow());
                };
                let l0 = (1i128 << 32) - l1 - l2;
                for (k, value) in self.values.iter_mut().enumerate() {
                    let v = |vertex: &Vertex| i128::from(vertex.values[k].raw());
                    *value =
                        Fixed::from_wide(round_shift(l0 * v(v0) + l1 * v(v1) + l2 * v(v2), 32))?;
                }
                (self.paint)(px, py, &self.values)?;
            }
        }
        Ok(())
    }

    /// Paints a patch as `2^d × 2^d` quadrilaterals of two triangles each,
    /// with the colors of their corners interpolated bilinearly, `v` by
    /// `v` and `u` by `u`.
    fn patch(&mut self, patch: &Patch, matrix: &Matrix) -> Result<()> {
        let device = patch
            .points
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&(x, y)| to_device(matrix, x, y))
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        let (xs, ys): (Vec<i64>, Vec<i64>) = device.iter().flatten().copied().unzip();
        let extent = |v: &[i64]| v.iter().max().unwrap() - v.iter().min().unwrap();
        let extent = extent(&xs).max(extent(&ys));
        // The least d of 2^d pixels ≥ 4 e, at most 8.
        let depth = (0..=MAX_DEPTH)
            .find(|&d| (1i128 << (d + FRACTION)) >= 4 * i128::from(extent))
            .unwrap_or(MAX_DEPTH);
        let n = 1i128 << depth;
        // The Bernstein numerators of k / n over n^3.
        let bernstein = |k: i128| -> [i128; 4] {
            let m = n - k;
            [m * m * m, 3 * k * m * m, 3 * k * k * m, k * k * k]
        };
        let weights: Vec<[i128; 4]> = (0..=n).map(bernstein).collect();
        let vertex = |i: i128, j: i128| -> Result<Vertex> {
            let (bu, bv) = (&weights[i as usize], &weights[j as usize]);
            let mut sum = (0i128, 0i128);
            for a in 0..4 {
                for b in 0..4 {
                    let w = bu[a] * bv[b];
                    sum.0 += i128::from(device[a][b].0) * w;
                    sum.1 += i128::from(device[a][b].1) * w;
                }
            }
            let shift = 6 * depth;
            let (x, y) = (round_shift(sum.0, shift), round_shift(sum.1, shift));
            // The bilinear weights of c00, c03, c33 and c30 in Q32.
            let unit = 32 - 2 * depth;
            let corners = [(n - i) * (n - j), (n - i) * j, i * j, i * (n - j)].map(|w| w << unit);
            let values = (0..patch.colors[0].len())
                .map(|k| {
                    let sum: i128 = corners
                        .iter()
                        .zip(&patch.colors)
                        .map(|(w, c)| w * i128::from(c[k].raw()))
                        .sum();
                    Fixed::from_wide(round_shift(sum, 32))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Vertex {
                x: x as i64,
                y: y as i64,
                values,
            })
        };
        let mut below: Vec<Vertex> = (0..=n).map(|i| vertex(i, 0)).collect::<Result<_>>()?;
        for j in 0..n {
            let above: Vec<Vertex> = (0..=n).map(|i| vertex(i, j + 1)).collect::<Result<_>>()?;
            for i in 0..n as usize {
                let (a, b, c, d) = (&below[i], &below[i + 1], &above[i + 1], &above[i]);
                self.triangle([a, b, d])?;
                self.triangle([b, c, d])?;
            }
            below = above;
        }
        Ok(())
    }
}
