//! Paths in device space, coverage, stroking and compositing (docs/adr/0003).
//!
//! Coordinates are integers in units of 1/256 pixel. The coverage is
//! accumulated in cells as FreeType's `ftgrays.c` does: each cell holds
//! the signed height of the edges that cross it (cover) and twice the
//! signed area to their left (area), and a row is swept from the left.

use crate::clip::{Clip, mul_alpha};
use crate::fixed::{div_round, isqrt};

/// A point in units of 1/256 pixel.
pub type Point = (i32, i32);

/// Subpixels per pixel.
pub const ONE: i32 = 256;
const ONE64: i64 = ONE as i64;

/// The coverage of a whole pixel: the area of a cell, doubled.
const FULL: i64 = ONE64 * ONE64 * 2;

/// A curve is split until its control points are within 1/16 pixel.
pub const FLATNESS: i64 = ONE64 / 16;
const MAX_DEPTH: u32 = 16;

/// The integers of the coordinates of a path: `i32` in device space, in
/// units of 1/256 pixel, and `i64` in user space, in units of 2^−32, for
/// the strokes under a CTM that does not keep angles (docs/adr/0027). The
/// geometry of the strokes is written once for both.
pub trait Coord: Copy + Eq + Ord + std::fmt::Debug + Default {
    /// The shift of the squared differences of the coordinates in the
    /// lengths of the dashes ([`segment_length`]): 32 for device space,
    /// whose lengths are in units of 2^−16 device units, and 0 for user
    /// space, whose lengths are in its units.
    const LENGTH_SHIFT: u32;
    /// The bits the components of a direction are shifted under
    /// ([`direction`]): 32 in device space, where the differences of
    /// coordinates are under 2^32 already, so nothing is shifted; 28 in
    /// user space, so that the products of the squared lengths of two
    /// directions stay within u128 in the test of the miter limit.
    const DIRECTION_BITS: u32;
    fn wide(self) -> i64;
    /// The value, which the caller knows to fit.
    fn narrow(v: i64) -> Self;
}

impl Coord for i32 {
    const LENGTH_SHIFT: u32 = 32;
    const DIRECTION_BITS: u32 = 32;
    fn wide(self) -> i64 {
        i64::from(self)
    }
    fn narrow(v: i64) -> i32 {
        v as i32
    }
}

impl Coord for i64 {
    const LENGTH_SHIFT: u32 = 0;
    const DIRECTION_BITS: u32 = 28;
    fn wide(self) -> i64 {
        self
    }
    fn narrow(v: i64) -> i64 {
        v
    }
}

/// A subpath of a [`Path`]: its points, and whether it is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subpath<'a, C = i32> {
    pub points: &'a [(C, C)],
    pub closed: bool,
}

/// A path of line segments in device space: the points of every subpath in
/// one `Vec`, and where each subpath starts, so that a path cleared and
/// built again keeps its buffers (docs/adr/0013).
pub type Path = PathOf<i32>;

/// A path of line segments with coordinates in `C` ([`Coord`]): the one of
/// device space is [`Path`]; the one of user space, for the strokes under
/// a CTM that does not keep angles, is `PathOf<i64>` (docs/adr/0027).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathOf<C> {
    points: Vec<(C, C)>,
    /// The index of the first point of each subpath, and whether it is closed.
    starts: Vec<(usize, bool)>,
}

impl<C> Default for PathOf<C> {
    fn default() -> PathOf<C> {
        PathOf {
            points: Vec::new(),
            starts: Vec::new(),
        }
    }
}

impl<C: Coord> PathOf<C> {
    pub fn new() -> PathOf<C> {
        PathOf::default()
    }

    /// Removes the subpaths and keeps the capacity of the buffers.
    pub fn clear(&mut self) {
        self.points.clear();
        self.starts.clear();
    }

    pub fn move_to(&mut self, p: (C, C)) {
        self.starts.push((self.points.len(), false));
        self.points.push(p);
    }

    /// Copies the path's subpaths after the existing subpaths.
    pub(crate) fn append(&mut self, path: &Self) {
        let start = self.points.len();
        self.points.extend_from_slice(&path.points);
        self.starts.extend(
            path.starts
                .iter()
                .map(|&(index, closed)| (start + index, closed)),
        );
    }

    /// The current point: the last point, or the start of a closed subpath.
    pub fn current_point(&self) -> Option<(C, C)> {
        self.starts.last().map(|&(start, closed)| {
            if closed {
                self.points[start]
            } else {
                self.points[self.points.len() - 1]
            }
        })
    }

    pub fn line_to(&mut self, p: (C, C)) {
        match self.starts.last() {
            Some(&(_, false)) => self.points.push(p),
            _ => {
                // After h, a segment starts a new subpath at the start of the closed one.
                let start = self.current_point().unwrap_or(p);
                self.move_to(start);
                self.points.push(p);
            }
        }
    }

    /// [`Path::curve_to`] with the curve split until the larger second
    /// difference of its control points is at most `flatness`, in the
    /// units of `C`, by the same subdivision; nothing is skipped
    /// (docs/adr/0027).
    pub fn curve_to_flat(&mut self, c1: (C, C), c2: (C, C), p: (C, C), flatness: i64) {
        let start = self.current_point().unwrap_or(c1);
        let mut first = true;
        flatten_plain_into(start, c1, c2, p, flatness, |q| {
            if first {
                self.line_to(q);
                first = false;
            } else {
                self.points.push(q);
            }
        });
    }

    pub fn close(&mut self) {
        if let Some(last) = self.starts.last_mut() {
            last.1 = true;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The points of every subpath.
    pub fn points(&self) -> &[(C, C)] {
        &self.points
    }

    pub fn subpaths(&self) -> impl Iterator<Item = Subpath<'_, C>> {
        let ends = self
            .starts
            .iter()
            .skip(1)
            .map(|&(start, _)| start)
            .chain(std::iter::once(self.points.len()));
        self.starts
            .iter()
            .zip(ends)
            .map(|(&(start, closed), end)| Subpath {
                points: &self.points[start..end],
                closed,
            })
    }

    /// Adds a closed polygon, reversed if its signed area is negative.
    fn push_positive(&mut self, polygon: &[(C, C)]) {
        let start = self.points.len();
        self.starts.push((start, true));
        self.points.extend_from_slice(polygon);
        if signed_area(polygon) < 0 {
            self.points[start..].reverse();
        }
    }
}

impl Path {
    pub fn curve_to(&mut self, c1: Point, c2: Point, p: Point) {
        self.curve_to_within(c1, c2, p, &Frame::NONE);
    }

    /// [`Path::curve_to`] on a canvas: the parts of the curve beyond the
    /// frame are one segment each (docs/adr/0022).
    pub fn curve_to_within(&mut self, c1: Point, c2: Point, p: Point, frame: &Frame) {
        self.curve_to_flat_within(c1, c2, p, frame, FLATNESS);
    }

    pub(crate) fn curve_to_flat_within(
        &mut self,
        c1: Point,
        c2: Point,
        p: Point,
        frame: &Frame,
        limit: i64,
    ) {
        self.curve_to_flat_limited([c1, c2, p], frame, limit, usize::MAX);
    }

    /// The maximum number of points allowed in the `(i32, i32)` dense grid
    /// so that accumulated cell `area` (`<= FULL` per edge) never overflows `i32`.
    pub(crate) fn curve_to_flat_limited(
        &mut self,
        [c1, c2, p]: [Point; 3],
        frame: &Frame,
        flatness: i64,
        max_points: usize,
    ) -> bool {
        let start = self.current_point().unwrap_or(c1);
        let mut first = true;
        if max_points == usize::MAX {
            return try_flatten_curve_into([start, c1, c2, p], frame, flatness, |q| {
                if first {
                    self.line_to(q);
                    first = false;
                } else {
                    self.points.push(q);
                }
                true
            });
        }
        // After the first point, the subpath is open: the others are pushed.
        let first_added = if self.starts.last().is_none_or(|&(_, closed)| closed) {
            2
        } else {
            1
        };
        try_flatten_curve_into([start, c1, c2, p], frame, flatness, |q| {
            let added = if first { first_added } else { 1 };
            if added > max_points.saturating_sub(self.points.len()) {
                return false;
            }
            if first {
                self.line_to(q);
                first = false;
            } else {
                self.points.push(q);
            }
            true
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

fn mid(a: Point, b: Point) -> Point {
    (
        ((i64::from(a.0) + i64::from(b.0)) >> 1) as i32,
        ((i64::from(a.1) + i64::from(b.1)) >> 1) as i32,
    )
}

/// The flatness of a curve: the larger second difference of its control points.
fn flatness(p0: Point, p1: Point, p2: Point, p3: Point) -> i64 {
    let second = |a: Point, b: Point, c: Point| {
        let dx = i64::from(a.0) - 2 * i64::from(b.0) + i64::from(c.0);
        let dy = i64::from(a.1) - 2 * i64::from(b.1) + i64::from(c.1);
        dx.abs().max(dy.abs())
    };
    second(p0, p1, p2).max(second(p1, p2, p3))
}

/// The size of a canvas in pixels, for the arithmetic of the cells
/// (docs/adr/0022).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub width: i64,
    pub height: i64,
}

impl Area {
    pub fn new(width: usize, height: usize) -> Area {
        Area {
            width: width as i64,
            height: height as i64,
        }
    }
}

/// The regions beyond a canvas and a margin around it, in device units: a
/// curve whose control points are all in one of them is one segment there
/// (docs/adr/0022). A point is beyond the frame above if y ≤ `top`, below
/// if y ≥ `bottom`, right if x ≥ `right`, and left if x ≤ `left`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Frame {
    /// No region: every curve is split as [`flatten_curve`] splits it.
    pub const NONE: Frame = Frame {
        left: i64::MIN,
        top: i64::MIN,
        right: i64::MAX,
        bottom: i64::MAX,
    };

    /// The frame `margin` units around a `width` × `height` canvas.
    pub fn around(width: usize, height: usize, margin: i64) -> Frame {
        Frame {
            left: -margin - 1,
            top: -margin,
            right: width as i64 * ONE64 + margin,
            bottom: height as i64 * ONE64 + margin,
        }
    }

    /// The bounds of four points: the least and the largest x and y.
    fn bounds(a: Point, b: Point, c: Point, d: Point) -> (i64, i64, i64, i64) {
        let (xs, ys) = (
            [a.0, b.0, c.0, d.0].map(i64::from),
            [a.1, b.1, c.1, d.1].map(i64::from),
        );
        (
            xs[0].min(xs[1]).min(xs[2]).min(xs[3]),
            xs[0].max(xs[1]).max(xs[2]).max(xs[3]),
            ys[0].min(ys[1]).min(ys[2]).min(ys[3]),
            ys[0].max(ys[1]).max(ys[2]).max(ys[3]),
        )
    }

    /// Whether the precomputed bounds are all in one region beyond the frame.
    #[inline]
    fn holds_bounds(&self, (xlo, xhi, ylo, yhi): (i64, i64, i64, i64)) -> bool {
        yhi <= self.top || ylo >= self.bottom || xlo >= self.right || xhi <= self.left
    }

    /// Whether the four points are all in one region beyond the frame.
    #[cfg(test)]
    fn holds(&self, a: Point, b: Point, c: Point, d: Point) -> bool {
        self.holds_bounds(Frame::bounds(a, b, c, d))
    }

    /// Whether both ends of a segment are in one region beyond the frame.
    fn holds_segment<C: Coord>(&self, a: (C, C), b: (C, C)) -> bool {
        let (xlo, xhi) = (a.0.wide().min(b.0.wide()), a.0.wide().max(b.0.wide()));
        let (ylo, yhi) = (a.1.wide().min(b.1.wide()), a.1.wide().max(b.1.wide()));
        yhi <= self.top || ylo >= self.bottom || xlo >= self.right || xhi <= self.left
    }

    /// Whether some point of the precomputed bounds is in a region beyond the frame.
    #[inline]
    fn reaches_bounds(&self, (xlo, xhi, ylo, yhi): (i64, i64, i64, i64)) -> bool {
        ylo <= self.top || yhi >= self.bottom || xhi >= self.right || xlo <= self.left
    }

    /// Whether some point of the bounds of the four points is in a region
    /// beyond the frame. If none is, no curve within those bounds is held
    /// by a region, so the curves split from one need not be checked.
    #[cfg(test)]
    fn reaches(&self, a: Point, b: Point, c: Point, d: Point) -> bool {
        self.reaches_bounds(Frame::bounds(a, b, c, d))
    }
}

/// The points that approximate a cubic Bézier curve, without `p0` and with
/// `p3`, by de Casteljau's subdivision at the midpoint.
pub fn flatten_curve(p0: Point, p1: Point, p2: Point, p3: Point) -> Vec<Point> {
    flatten_curve_within(p0, p1, p2, p3, &Frame::NONE)
}

/// [`flatten_curve`] on a canvas: the parts of the curve beyond the frame
/// are one segment each (docs/adr/0022).
pub fn flatten_curve_within(
    p0: Point,
    p1: Point,
    p2: Point,
    p3: Point,
    frame: &Frame,
) -> Vec<Point> {
    let mut out = Vec::new();
    flatten_curve_into(p0, p1, p2, p3, frame, FLATNESS, |q| out.push(q));
    out
}

/// The points of [`flatten_curve`], given to `emit` in order: a curve that
/// is flat enough, or at the deepest level, gives its end point; another is
/// split at its midpoint, first half first. The recursion is at most
/// MAX_DEPTH deep, and keeps only the curves of the levels it is in
/// (docs/adr/0015). A curve whose control points are all in one region
/// beyond the frame gives its end point too: the points it would give are
/// within the bounds of its control points (a midpoint is between its
/// ends), so they and the one segment are in the same region, where the
/// cells change no pixel, or only add to a row the cover from the start
/// to the end (docs/adr/0022).
fn flatten_curve_into(
    p0: Point,
    p1: Point,
    p2: Point,
    p3: Point,
    frame: &Frame,
    limit: i64,
    mut emit: impl FnMut(Point),
) {
    try_flatten_curve_into([p0, p1, p2, p3], frame, limit, |q| {
        emit(q);
        true
    });
}

fn try_flatten_curve_into(
    [p0, p1, p2, p3]: [Point; 4],
    frame: &Frame,
    limit: i64,
    mut emit: impl FnMut(Point) -> bool,
) -> bool {
    // Once a curve is strictly inside the frame (`!reaches`), all midpoint
    // subdivisions remain inside, so `holds` never triggers in that subtree.
    fn split_plain(
        curve: [Point; 4],
        depth: u32,
        limit: i64,
        emit: &mut impl FnMut(Point) -> bool,
    ) -> bool {
        let mut stack: [([Point; 4], u32); MAX_DEPTH as usize + 1] =
            [([(0, 0); 4], 0); MAX_DEPTH as usize + 1];
        stack[0] = (curve, depth);
        let mut sp = 1usize;
        while sp > 0 {
            sp -= 1;
            let ([a, b, c, d], depth) = stack[sp];
            if depth >= MAX_DEPTH || flatness(a, b, c, d) <= limit {
                if !emit(d) {
                    return false;
                }
                continue;
            }
            let ab = mid(a, b);
            let bc = mid(b, c);
            let cd = mid(c, d);
            let abc = mid(ab, bc);
            let bcd = mid(bc, cd);
            let m = mid(abc, bcd);
            // Push right child first so left child is popped and visited first.
            stack[sp] = ([m, bcd, cd, d], depth + 1);
            stack[sp + 1] = ([a, ab, abc, m], depth + 1);
            sp += 2;
        }
        true
    }

    fn split_framed(
        [a, b, c, d]: [Point; 4],
        depth: u32,
        frame: &Frame,
        limit: i64,
        emit: &mut impl FnMut(Point) -> bool,
    ) -> bool {
        if depth >= MAX_DEPTH || flatness(a, b, c, d) <= limit {
            return emit(d);
        }
        let ab = mid(a, b);
        let bc = mid(b, c);
        let cd = mid(c, d);
        let abc = mid(ab, bc);
        let bcd = mid(bc, cd);
        let m = mid(abc, bcd);
        let next_depth = depth + 1;
        for child in [[a, ab, abc, m], [m, bcd, cd, d]] {
            let bounds = Frame::bounds(child[0], child[1], child[2], child[3]);
            let ok = if frame.holds_bounds(bounds) {
                emit(child[3])
            } else if !frame.reaches_bounds(bounds) {
                split_plain(child, next_depth, limit, emit)
            } else {
                split_framed(child, next_depth, frame, limit, emit)
            };
            if !ok {
                return false;
            }
        }
        true
    }

    let bounds = Frame::bounds(p0, p1, p2, p3);
    if frame.holds_bounds(bounds) {
        return emit(p3);
    }
    if !frame.reaches_bounds(bounds) {
        return split_plain([p0, p1, p2, p3], 0, limit, &mut emit);
    }
    split_framed([p0, p1, p2, p3], 0, frame, limit, &mut emit)
}

/// The points of [`flatten_curve`] with the flatness `limit` in the units
/// of `C`, and no region skipped: the same subdivision, in i128, for the
/// curves of user space and the discs of their caps and joins
/// (docs/adr/0027). With `FLATNESS` and coordinates of device space, the
/// points are those of [`flatten_curve`].
pub fn flatten_plain_into<C: Coord>(
    p0: (C, C),
    p1: (C, C),
    p2: (C, C),
    p3: (C, C),
    limit: i64,
    mut emit: impl FnMut((C, C)),
) {
    type W = (i128, i128);
    fn widen<C: Coord>(p: (C, C)) -> W {
        (i128::from(p.0.wide()), i128::from(p.1.wide()))
    }
    fn mid(a: W, b: W) -> W {
        ((a.0 + b.0) >> 1, (a.1 + b.1) >> 1)
    }
    fn flat(p0: W, p1: W, p2: W, p3: W) -> i128 {
        let second = |a: W, b: W, c: W| {
            let dx = a.0 - 2 * b.0 + c.0;
            let dy = a.1 - 2 * b.1 + c.1;
            dx.abs().max(dy.abs())
        };
        second(p0, p1, p2).max(second(p1, p2, p3))
    }
    fn split<C: Coord>(
        a: W,
        b: W,
        c: W,
        d: W,
        depth: u32,
        limit: i128,
        emit: &mut impl FnMut((C, C)),
    ) {
        if depth >= MAX_DEPTH || flat(a, b, c, d) <= limit {
            emit((C::narrow(d.0 as i64), C::narrow(d.1 as i64)));
            return;
        }
        let ab = mid(a, b);
        let bc = mid(b, c);
        let cd = mid(c, d);
        let abc = mid(ab, bc);
        let bcd = mid(bc, cd);
        let m = mid(abc, bcd);
        split(a, ab, abc, m, depth + 1, limit, emit);
        split(m, bcd, cd, d, depth + 1, limit, emit);
    }
    split(
        widen(p0),
        widen(p1),
        widen(p2),
        widen(p3),
        0,
        i128::from(limit),
        &mut emit,
    );
}

#[cfg(test)]
thread_local! {
    /// The calls of `add` by [`render_line`] on this thread, for the tests
    /// of the work off the canvas (docs/adr/0022).
    static ADDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts a call of `add`.
#[inline]
fn count_add() {
    #[cfg(test)]
    ADDS.with(|c| c.set(c.get() + 1));
}

/// The number of calls of `add` by [`render_line`] while `f` runs on this
/// thread, with its result.
#[cfg(test)]
pub(crate) fn counting_adds<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let before = ADDS.with(std::cell::Cell::get);
    let result = f();
    (result, ADDS.with(std::cell::Cell::get) - before)
}

/// A cell: (row, column, cover, area).
pub(crate) type Cell = (i32, i32, i64, i64);

/// Sorts the cells by row and column and adds the values of the same cell
/// into one. The sums of integers do not depend on the order of the
/// additions, so this gives the cells of a map from (row, column)
/// (docs/adr/0011).
fn merge(cells: &mut Vec<Cell>) {
    cells.sort_unstable_by_key(|&(row, col, _, _)| (row, col));
    // dedup_by gives the later cell first, and keeps the earlier one.
    cells.dedup_by(|later, earlier| {
        let same = (later.0, later.1) == (earlier.0, earlier.1);
        if same {
            earlier.2 += later.2;
            earlier.3 += later.3;
        }
        same
    });
}

/// The multiples of ONE strictly between `a` and `b`, from `a` to `b`.
fn crossings(a: i64, b: i64) -> impl Iterator<Item = i64> {
    crossings_within(a, b, i64::MIN, i64::MAX)
}

/// The multiples k · ONE of [`crossings`] with `k0 ≤ k ≤ k1`, in the same
/// order: the crossings on the rows or the columns of a canvas, without
/// walking the others (docs/adr/0022).
fn crossings_within(a: i64, b: i64, k0: i64, k1: i64) -> impl Iterator<Item = i64> {
    let (lo, hi) = (a.min(b), a.max(b));
    let first = (lo.div_euclid(ONE64) + 1).max(k0);
    let last = (hi - 1).div_euclid(ONE64).min(k1);
    let count = (last - first + 1).max(0);
    (0..count).map(move |i| if a <= b { first + i } else { last - i } * ONE64)
}

/// b at the point where a is `at`, on the line from (a0, b0) to (a1, b1).
/// The product fits in i64 for most segments, whose division is faster
/// and gives the same quotient (docs/adr/0015). Only the tests compare with
/// it now, since [`interpolations`] carries the crossings (docs/adr/0020).
#[cfg(test)]
fn interpolate(a0: i64, a1: i64, b0: i64, b1: i64, at: i64) -> i64 {
    // With a negative divisor, both are negated; a product that does not
    // fit, or whose negation does not, goes through i128.
    let d = a1 - a0;
    let n = (b1 - b0).checked_mul(at - a0);
    let (n, d) = if d < 0 {
        (n.and_then(i64::checked_neg), -d)
    } else {
        (n, d)
    };
    match n {
        Some(n) => b0 + crate::fixed::div_round_i64(n, d),
        None => {
            b0 + div_round(
                i128::from(b1 - b0) * i128::from(at - a0),
                i128::from(a1 - a0),
            ) as i64
        }
    }
}

/// The integers the crossings are carried in: i64 for the segments within
/// its bounds, i128 for the others (docs/adr/0020).
trait Carry:
    Copy
    + Ord
    + From<i64>
    + std::ops::Add<Output = Self>
    + std::ops::Sub<Output = Self>
    + std::ops::Mul<Output = Self>
{
    /// The Euclidean quotient and remainder by a positive `d`.
    fn euclid(self, d: Self) -> (Self, Self);
    /// Those of the product `db · delta`, which may pass the integers of
    /// the carrier when `delta` is far from 0 (docs/adr/0022).
    fn product_euclid(db: Self, delta: Self, d: Self) -> (Self, Self);
    fn is_odd(self) -> bool;
    /// The value, which the caller knows to be within i64.
    fn narrow(self) -> i64;
}

impl Carry for i64 {
    fn euclid(self, d: i64) -> (i64, i64) {
        (self.div_euclid(d), self.rem_euclid(d))
    }
    fn product_euclid(db: i64, delta: i64, d: i64) -> (i64, i64) {
        // The quotient is at most |db| and the remainder below d, which
        // fit; only the product may not.
        match db.checked_mul(delta) {
            Some(n) => n.euclid(d),
            None => {
                let (q, r) = (i128::from(db) * i128::from(delta)).euclid(i128::from(d));
                (q as i64, r as i64)
            }
        }
    }
    fn is_odd(self) -> bool {
        self & 1 == 1
    }
    fn narrow(self) -> i64 {
        self
    }
}

impl Carry for i128 {
    fn euclid(self, d: i128) -> (i128, i128) {
        (self.div_euclid(d), self.rem_euclid(d))
    }
    fn product_euclid(db: i128, delta: i128, d: i128) -> (i128, i128) {
        (db * delta).euclid(d)
    }
    fn is_odd(self) -> bool {
        self & 1 == 1
    }
    fn narrow(self) -> i64 {
        self as i64
    }
}

/// The crossings of one segment, carried in `T`: the products are taken
/// to a positive divisor `d`; after the first crossing, the Euclidean
/// quotient and remainder of the last one and those of the step.
struct Carrier<T> {
    a0: T,
    b0: T,
    db: T,
    d: T,
    last: Option<(T, T, T)>,
    step: Option<(T, T)>,
}

impl<T: Carry> Carrier<T> {
    fn new(a0: T, a1: T, b0: T, b1: T) -> Carrier<T> {
        let (db, d) = if a1 < a0 {
            (b0 - b1, a0 - a1)
        } else {
            (b1 - b0, a1 - a0)
        };
        Carrier {
            a0,
            b0,
            db,
            d,
            last: None,
            step: None,
        }
    }

    /// b at the crossing `at`, rounded to the nearest, ties to even, as
    /// `div_round` of its own product gives it.
    fn at(&mut self, at: i64) -> i64 {
        let (at, d) = (T::from(at), self.d);
        let (q, r) = match self.last {
            None => T::product_euclid(self.db, at - self.a0, d),
            Some((last, q, r)) => {
                let db = self.db;
                let (dq, dr) = *self
                    .step
                    .get_or_insert_with(|| (db * (at - last)).euclid(d));
                let (q, r) = (q + dq, r + dr);
                if r >= d {
                    (q + T::from(1), r - d)
                } else {
                    (q, r)
                }
            }
        };
        self.last = Some((at, q, r));
        let up = r > d - r || (r == d - r && q.is_odd());
        (self.b0 + q + T::from(i64::from(up))).narrow()
    }
}

/// The carrier in i64 of the segment from (a0, b0) to (a1, b1), if its
/// values stay within i64: with |db| ≤ 2^54 and d ≤ 2^61, the product of
/// the step (256) is at most 2^62 in size, the quotient at most |db|, and
/// the remainders below 2d; the rounded b is between b0 and b1
/// (docs/adr/0020). The first crossing is within 256 of a0 for a whole
/// segment, but may be anywhere between a0 and a1 for the rows of a
/// canvas, so its product is taken in i128 when it passes i64
/// (docs/adr/0022).
fn narrow_carrier(a0: i64, a1: i64, b0: i64, b1: i64) -> Option<Carrier<i64>> {
    let (db, d) = if a1 < a0 {
        (b0.checked_sub(b1)?, a0.checked_sub(a1)?)
    } else {
        (b1.checked_sub(b0)?, a1.checked_sub(a0)?)
    };
    (db.unsigned_abs() <= 1 << 54 && d <= 1 << 61).then(|| Carrier::new(a0, a1, b0, b1))
}

/// The path [`interpolations`] takes for a segment, for the tests.
#[cfg(test)]
fn crossing_path(a0: i64, a1: i64, b0: i64, b1: i64) -> &'static str {
    narrow_carrier(a0, a1, b0, b1).map_or("i128", |_| "i64")
}

/// The carrier of a segment: in i64 within its bounds, or in i128.
enum Carriers {
    Narrow(Carrier<i64>),
    Wide(Carrier<i128>),
}

/// `(at, b)` for each `at` of `ats`, with b at `at` on the line from
/// (a0, b0) to (a1, b1), rounded as one division in i128 would. The `ats`
/// are `crossings(a0, a1)`: the first within 256 of a0, then 256 apart, so
/// the quotient and the remainder are carried from one to the next with
/// one division for the first and one for the step: the Euclidean quotient
/// and remainder of n + Δ are those of n plus those of Δ, with one carry
/// (docs/adr/0019). Any i64 is taken, in i64 or in i128 (docs/adr/0020).
fn interpolations(
    a0: i64,
    a1: i64,
    b0: i64,
    b1: i64,
    ats: impl Iterator<Item = i64>,
) -> impl Iterator<Item = (i64, i64)> {
    let w = i128::from;
    let mut carrier = narrow_carrier(a0, a1, b0, b1).map_or_else(
        || Carriers::Wide(Carrier::new(w(a0), w(a1), w(b0), w(b1))),
        Carriers::Narrow,
    );
    ats.map(move |at| {
        let b = match &mut carrier {
            Carriers::Narrow(c) => c.at(at),
            Carriers::Wide(c) => c.at(at),
        };
        (at, b)
    })
}

/// Adds a line segment to the cells through `add(row, column, cover, area)`.
/// The segment is split at the rows, with y exact and x interpolated, and
/// each piece at the columns, with x exact and y interpolated within the
/// row. This is the innermost loop of filling, so the pieces are walked
/// with plain loops (docs/adr/0014).
///
/// Only the crossings with the rows of the canvas are walked
/// (docs/adr/0022): a piece with an end above or below them is in a row
/// beyond the canvas, where the cells change no pixel, and
/// [`render_row_piece`] drops it by its row. The loop is the one of a whole
/// segment, so that the crossings are carried as fast.
pub(crate) fn render_line(
    add: &mut impl FnMut(i32, i32, i64, i64),
    p0: Point,
    p1: Point,
    area: Area,
) {
    let (x0, y0, x1, y1) = (
        i64::from(p0.0),
        i64::from(p0.1),
        i64::from(p1.0),
        i64::from(p1.1),
    );
    if y0 == y1 {
        return;
    }
    let mut last = (x0, y0);
    for (y, x) in interpolations(y0, y1, x0, x1, crossings_within(y0, y1, 0, area.height)) {
        let p = (x, y);
        render_row_piece(add, last, p, area);
        last = p;
    }
    render_row_piece(add, last, (x1, y1), area);
}

/// Adds the piece of a segment within one row of a canvas (docs/adr/0022).
/// A piece in a row beyond the canvas changes no pixel and is dropped.
/// Only the columns of the canvas are walked: a cell right of them (x ≥ W)
/// changes no pixel and is dropped; the cells left of them (x < 0) only
/// add their cover to the row, so the part of the piece there, which is at
/// most the first or the last cell, is one cell of column −1 without area,
/// with the height of the part.
fn render_row_piece(
    add: &mut impl FnMut(i32, i32, i64, i64),
    a: (i64, i64),
    b: (i64, i64),
    area: Area,
) {
    let ((ax, ay), (bx, by)) = (a, b);
    let row = ay.min(by).div_euclid(ONE64);
    if !(0..area.height).contains(&row) {
        return;
    }
    let row = row as i32;
    let (ylo, yhi) = (ay.min(by), ay.max(by));
    let width = area.width;
    let wu = width * ONE64;
    let (xlo, xhi) = (ax.min(bx), ax.max(bx));
    if xlo >= 0 && xhi < wu {
        // Within the columns of the canvas, as most pieces are.
        const _: () = assert!(ONE64 == 256);
        if (ax >> 8) == (bx >> 8) {
            let col = ax >> 8;
            let (fx0, fx1) = (ax - (col << 8), bx - (col << 8));
            let height = by - ay;
            count_add();
            add(row, col as i32, height, (fx0 + fx1) * height);
            return;
        }
        let mut last = (ax, ay);
        if ax != bx {
            for (x, y) in interpolations(ax, bx, ay, by, crossings(ax, bx)) {
                let p = (x, y.clamp(ylo, yhi));
                cell(add, row, last, p);
                last = p;
            }
        }
        cell(add, row, last, (bx, by));
        return;
    }
    // A cell with x < 0 is left of the canvas, one with x ≥ W right of it.
    let mut cell_within = |c: (i64, i64), d: (i64, i64)| {
        let x = c.0.min(d.0);
        if x < 0 {
            count_add();
            add(row, -1, d.1 - c.1, 0);
        } else if x < wu {
            cell(add, row, c, d);
        }
    };
    let mut last = (ax, ay);
    if ax != bx {
        for (x, y) in interpolations(ax, bx, ay, by, crossings_within(ax, bx, 0, width)) {
            let p = (x, y.clamp(ylo, yhi));
            cell_within(last, p);
            last = p;
        }
    }
    cell_within(last, (bx, by));
}

/// Adds the cell of the piece from `c` to `d` within one column of `row`.
#[inline]
fn cell(
    add: &mut impl FnMut(i32, i32, i64, i64),
    row: i32,
    (cx, cy): (i64, i64),
    (dx, dy): (i64, i64),
) {
    let col = cx.min(dx).div_euclid(ONE64);
    let (fx0, fx1) = (cx - col * ONE64, dx - col * ONE64);
    let height = dy - cy;
    count_add();
    add(row, col as i32, height, (fx0 + fx1) * height);
}

/// The opacity of a pixel from its signed coverage.
fn alpha(value: i64, rule: FillRule) -> u8 {
    let v = value.abs();
    let v = match rule {
        FillRule::NonZero => v.min(FULL),
        FillRule::EvenOdd => {
            let v = v % (2 * FULL);
            if v > FULL { 2 * FULL - v } else { v }
        }
    };
    ((v * 255 + FULL / 2) / FULL) as u8
}

/// How a path becomes the opacities of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scan {
    /// The share of each pixel that the path covers (docs/adr/0003).
    #[default]
    Coverage,
    /// Whole pixels, by their centers, without losing what lies between the
    /// centers: the plates of a RIP job (docs/adr/0151).
    Centers,
}

/// The buffers of filling: the cells, the dense grid of a small path (zero
/// between fills) and the touched span of each of its rows, the pixels, and
/// the opacities of one row, kept between the fills of a page (docs/adr/0013,
/// 0014), and how the paths are scanned.
#[derive(Clone, Debug, Default)]
pub struct Scratch {
    scan: Scan,
    centers: centers::Buffers,
    cells: Vec<Cell>,
    grid: Vec<(i32, i32)>,
    spans: Vec<(i64, i64)>,
    pixels: Vec<(usize, usize, u8)>,
    alphas: Vec<u8>,
    canvas_fill_ns: u64,
    pub(crate) u_table: Vec<(usize, usize, u64)>,
    pub(crate) mu_table: Vec<(usize, usize, u64)>,
}

impl Scratch {
    pub(crate) fn scan(&self) -> Scan {
        self.scan
    }

    /// The buffers of a page whose paths are scanned by `scan`.
    pub(crate) fn scanning(scan: Scan) -> Scratch {
        Scratch {
            scan,
            ..Scratch::default()
        }
    }

    /// The rows and the columns of the pixels that a path can paint, as
    /// [`grid_bounds`] gives them for its cells.
    pub(crate) fn bounds(
        &self,
        path: &Path,
        width: usize,
        height: usize,
    ) -> Option<(i64, i64, i64, i64)> {
        match self.scan {
            Scan::Coverage => grid_bounds(path, width, height),
            Scan::Centers => bounds_of(path, width, height, centers::paints),
        }
    }

    pub(crate) fn take_canvas_fill_ns(&mut self) -> u64 {
        std::mem::take(&mut self.canvas_fill_ns)
    }
}

/// The largest number of cells of a dense grid (docs/adr/0014).
const MAX_GRID: i64 = 1 << 16;

/// The largest number of points allowed in the `(i32, i32)` dense grid
/// so that accumulated cell `area` (`<= FULL` per edge) never overflows `i32`.
const MAX_DENSE_POINTS: usize = (i32::MAX as usize) / (FULL as usize); // 16_383

/// The pixels a path covers on a `width` × `height` canvas, as (x, y,
/// opacity) in the order of rows and columns, without the empty ones. Every
/// subpath is closed for filling.
pub fn coverage(
    path: &Path,
    rule: FillRule,
    width: usize,
    height: usize,
) -> Vec<(usize, usize, u8)> {
    coverage_with(path, rule, width, height, &mut Scratch::default()).to_vec()
}

/// Calls `f` with the segments of the subpaths, closed for filling.
fn for_each_edge(path: &Path, mut f: impl FnMut(Point, Point)) {
    path.subpaths()
        .filter(|s| s.points.len() > 1)
        .for_each(|s| {
            s.points.windows(2).for_each(|w| f(w[0], w[1]));
            f(s.points[s.points.len() - 1], s.points[0]);
        });
}

/// The rows and the columns of the cells that can change the pixels of a
/// path on a `width` × `height` canvas: rows in the canvas, and columns
/// from −1, where the cells left of the canvas are summed, to the last
/// column of the canvas. `None` if no cell can.
pub(crate) fn grid_bounds(
    path: &Path,
    width: usize,
    height: usize,
) -> Option<(i64, i64, i64, i64)> {
    bounds_of(path, width, height, |s| s.points.len() > 1)
}

/// [`grid_bounds`] of the subpaths that `paints` holds.
fn bounds_of(
    path: &Path,
    width: usize,
    height: usize,
    paints: impl Fn(&Subpath) -> bool,
) -> Option<(i64, i64, i64, i64)> {
    let (min, max) = path
        .subpaths()
        .filter(paints)
        .flat_map(|s| s.points.iter())
        .fold(None, |acc: Option<(Point, Point)>, &(x, y)| {
            Some(match acc {
                None => ((x, y), (x, y)),
                Some((lo, hi)) => ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y))),
            })
        })?;
    let cell = |v: i32| i64::from(v).div_euclid(ONE64);
    let rows = (cell(min.1).max(0), cell(max.1).min(height as i64 - 1));
    let cols = (cell(min.0).max(-1), cell(max.0).min(width as i64 - 1));
    (rows.0 <= rows.1 && cols.0 <= cols.1).then_some((rows.0, rows.1, cols.0, cols.1))
}

/// [`coverage`] in the buffers of `scratch`. The cells of a path whose
/// cells fit in MAX_GRID are summed in a dense grid; the others are sorted
/// and merged. Both give the same pixels: a cell left of the canvas only
/// adds its cover to the row, one right of it or outside the rows changes
/// no pixel, and an empty cell gives the pixel of the span it is in.
pub fn coverage_with<'s>(
    path: &Path,
    rule: FillRule,
    width: usize,
    height: usize,
    scratch: &'s mut Scratch,
) -> &'s [(usize, usize, u8)] {
    let mut pixels = std::mem::take(&mut scratch.pixels);
    pixels.clear();
    visit_coverage(path, rule, width, height, scratch, |x, y, a| {
        pixels.push((x, y, a))
    });
    scratch.pixels = pixels;
    &scratch.pixels
}

/// Calls `visit(x, y, opacity)` with the pixels of [`coverage`], in the same
/// order, without collecting them (docs/adr/0015).
pub fn visit_coverage(
    path: &Path,
    rule: FillRule,
    width: usize,
    height: usize,
    scratch: &mut Scratch,
    mut visit: impl FnMut(usize, usize, u8),
) {
    visit_rows(path, rule, width, height, scratch, |y, x0, alphas| {
        if crate::stop::requested() {
            return;
        }
        alphas
            .iter()
            .zip(x0..)
            .filter(|&(&a, _)| a > 0)
            .for_each(|(&a, x)| visit(x, y, a));
    });
}

enum DenseGrid {
    Empty,
    Ready { row0: i64, col0: i64, cols: i64 },
    Sparse,
}

fn build_dense_grid(
    path: &Path,
    width: usize,
    height: usize,
    grid: &mut Vec<(i32, i32)>,
    spans: &mut Vec<(i64, i64)>,
) -> DenseGrid {
    let Some((row0, row1, col0, col1)) = grid_bounds(path, width, height) else {
        return DenseGrid::Empty;
    };
    let cols = col1 - col0 + 1;
    let rows = row1 - row0 + 1;
    let Some(total) = rows.checked_mul(cols) else {
        return DenseGrid::Sparse;
    };
    if total > MAX_GRID || path.points().len() > MAX_DENSE_POINTS {
        return DenseGrid::Sparse;
    }
    // The grid is zero between fills: it only grows, and the slots a
    // fill touches are zeroed after its sweep.
    if grid.len() < total as usize {
        grid.resize(total as usize, (0, 0));
    }
    // The first and the last slot of each row that a cell was added to.
    spans.clear();
    spans.resize(rows as usize, (i64::MAX, i64::MIN));
    let mut add = |row: i32, col: i32, cover: i64, area: i64| {
        let (row, col) = (i64::from(row), i64::from(col).max(-1));
        if (row0..=row1).contains(&row) && col <= col1 {
            let (i, j) = ((row - row0) as usize, col - col0);
            let slot = &mut grid[i * cols as usize + j as usize];
            debug_assert!(i32::try_from(cover).is_ok());
            debug_assert!(i32::try_from(area).is_ok());
            debug_assert!(slot.0.checked_add(cover as i32).is_some());
            debug_assert!(slot.1.checked_add(area as i32).is_some());
            slot.0 += cover as i32;
            slot.1 += area as i32;
            let span = &mut spans[i];
            *span = (span.0.min(j), span.1.max(j));
        }
    };
    let area = Area::new(width, height);
    for_each_edge(path, |a, b| render_line(&mut add, a, b, area));
    DenseGrid::Ready { row0, col0, cols }
}

fn visit_sparse_rows(
    path: &Path,
    rule: FillRule,
    (width, height): (usize, usize),
    cells: &mut Vec<Cell>,
    pixels: &mut Vec<(usize, usize, u8)>,
    alphas: &mut Vec<u8>,
    mut visit: impl FnMut(usize, usize, &[u8]),
) {
    cells.clear();
    let mut add = |row, col, cover, area| cells.push((row, col, cover, area));
    let area = Area::new(width, height);
    for_each_edge(path, |a, b| render_line(&mut add, a, b, area));
    merge(cells);
    pixels.clear();
    sweep_into(cells, rule, width, height, pixels);
    pixels.chunk_by(|a, b| a.1 == b.1).for_each(|row| {
        let (x0, y) = (row[0].0, row[0].1);
        let x1 = row[row.len() - 1].0;
        alphas.clear();
        alphas.resize(x1 - x0 + 1, 0);
        row.iter().for_each(|&(x, _, a)| alphas[x - x0] = a);
        visit(y, x0, alphas);
    });
}

/// Calls `visit(y, x, opacities)` with the pixels of [`coverage`] by runs of
/// a row: the pixels from `x` have the opacities, 0 included, in order. The
/// runs come in the order of the pixels, and no run is empty. With
/// [`Scan::Centers`], the opacities are 255 (docs/adr/0151).
pub(crate) fn visit_rows(
    path: &Path,
    rule: FillRule,
    width: usize,
    height: usize,
    scratch: &mut Scratch,
    mut visit: impl FnMut(usize, usize, &[u8]),
) {
    if scratch.scan == Scan::Centers {
        return centers::visit(path, rule, (width, height), &mut scratch.centers, visit);
    }
    let Scratch {
        cells,
        grid,
        spans,
        pixels,
        alphas,
        ..
    } = scratch;
    match build_dense_grid(path, width, height, grid, spans) {
        DenseGrid::Empty => {}
        DenseGrid::Ready { row0, col0, cols } => {
            // Each row is swept from the left over the slots between the first
            // and the last added to: a slot of 0 gives the pixel of the span it
            // is in (docs/adr/0015), so the slots before the first give no
            // pixel, and those after the last the pixel of the cover of the row,
            // as the columns right of the grid do. The slot of column −1, if
            // any, only adds its cover.
            let w = width as i64;
            let left = i64::from(col0 < 0);
            grid.chunks_mut(cols as usize)
                .zip(spans.iter())
                .zip(row0..)
                .filter(|((_, span), _)| span.0 <= span.1)
                .for_each(|((slots, &(lo, hi)), row)| {
                    let first = lo.max(left);
                    let mut cover: i64 = slots[lo as usize..first as usize]
                        .iter()
                        .map(|&(c, _)| i64::from(c))
                        .sum();
                    alphas.clear();
                    if first <= hi {
                        alphas.extend(slots[first as usize..=hi as usize].iter().map(
                            |&(c, area)| {
                                cover += i64::from(c);
                                alpha(cover * 2 * ONE64 - i64::from(area), rule)
                            },
                        ));
                        visit(row as usize, (col0 + first) as usize, alphas);
                    }
                    slots[lo as usize..=hi as usize].fill((0, 0));
                    let a = alpha(cover * 2 * ONE64, rule);
                    let tail = col0 + hi + 1;
                    if a > 0 && tail < w {
                        alphas.clear();
                        alphas.resize((w - tail) as usize, a);
                        visit(row as usize, tail as usize, alphas);
                    }
                });
        }
        DenseGrid::Sparse => {
            visit_sparse_rows(path, rule, (width, height), cells, pixels, alphas, visit);
        }
    }
}

/// The pixels of the cells, sorted by row and column with one cell each.
#[cfg(test)]
pub(crate) fn sweep(
    cells: &[Cell],
    rule: FillRule,
    width: usize,
    height: usize,
) -> Vec<(usize, usize, u8)> {
    let mut out = Vec::new();
    sweep_into(cells, rule, width, height, &mut out);
    out
}

/// Adds the pixels of the cells to `out`.
fn sweep_into(
    cells: &[Cell],
    rule: FillRule,
    width: usize,
    height: usize,
    out: &mut Vec<(usize, usize, u8)>,
) {
    let (w, h) = (width as i64, height as i64);
    cells
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|row_cells| (0..h).contains(&i64::from(row_cells[0].0)))
        .for_each(|row_cells| {
            let row = row_cells[0].0 as usize;
            let mut cover = 0i64;
            row_cells
                .iter()
                .enumerate()
                .for_each(|(i, &(_, col, c, area))| {
                    cover += c;
                    let col = i64::from(col);
                    if (0..w).contains(&col) {
                        let a = alpha(cover * 2 * ONE64 - area, rule);
                        if a > 0 {
                            out.push((col as usize, row, a));
                        }
                    }
                    let next = row_cells.get(i + 1).map_or(w, |&(_, c, _, _)| i64::from(c));
                    let a = alpha(cover * 2 * ONE64, rule);
                    if a > 0 {
                        (col + 1).max(0)..next.min(w)
                    } else {
                        0..0
                    }
                    .for_each(|x| out.push((x as usize, row, a)));
                });
        });
}

/// Twice the signed area of a polygon (the shoelace formula).
pub fn signed_area<C: Coord>(points: &[(C, C)]) -> i128 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| {
            i128::from(a.0.wide()) * i128::from(b.1.wide())
                - i128::from(b.0.wide()) * i128::from(a.1.wide())
        })
        .sum()
}

fn add<C: Coord>(p: (C, C), v: (i64, i64)) -> (C, C) {
    (C::narrow(p.0.wide() + v.0), C::narrow(p.1.wide() + v.1))
}

fn neg(v: (i64, i64)) -> (i64, i64) {
    (-v.0, -v.1)
}

/// The left normal of a direction, `half` units long.
fn normal(d: (i64, i64), half: i64) -> (i64, i64) {
    let len = isqrt((i128::from(d.0) * i128::from(d.0) + i128::from(d.1) * i128::from(d.1)) as u128)
        as i128;
    (
        div_round(-i128::from(d.1) * i128::from(half), len) as i64,
        div_round(i128::from(d.0) * i128::from(half), len) as i64,
    )
}

/// The vector along a direction, `half` units long, rounded as the normal
/// is: the extension of a square cap (docs/adr/0027).
fn along(d: (i64, i64), half: i64) -> (i64, i64) {
    let (nx, ny) = normal(d, half);
    (ny, -nx)
}

/// The difference of two points.
fn delta<C: Coord>(a: (C, C), b: (C, C)) -> (i64, i64) {
    (b.0.wide() - a.0.wide(), b.1.wide() - a.1.wide())
}

/// The direction from `a` to `b` for the normals and the joins, with its
/// components under 2^[`Coord::DIRECTION_BITS`]: the differences of device
/// coordinates are under 2^32 already, and those of user space are shifted
/// right until they are under 2^28, which keeps their angle to 2^−27
/// (docs/adr/0027).
fn direction<C: Coord>(a: (C, C), b: (C, C)) -> (i64, i64) {
    let d = delta(a, b);
    let bits = 64 - (d.0.unsigned_abs() | d.1.unsigned_abs()).leading_zeros();
    let shift = bits.saturating_sub(C::DIRECTION_BITS);
    (d.0 >> shift, d.1 >> shift)
}

/// The join of a stroke (`j`): a miter within the limit, the Q32.32 raw
/// value of `M`, and a bevel past it; a round join; or a bevel
/// (docs/adr/0027).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter(i64),
    Round,
    Bevel,
}

/// The miter limit of 10 as [`Join::Miter`] holds it: the joins of
/// docs/adr/0003 and docs/adr/0025.
pub const MITER_10: Join = Join::Miter(10 << 32);

/// The cap of a stroke (`J`): butt, round (docs/adr/0025) or square
/// (docs/adr/0027).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

/// Adds the polygon of the join at `v` between the directions `d1` and
/// `d2` to `out`: a miter if it is within the limit, a bevel otherwise,
/// or the disc of a round join.
fn join<C: Coord>(
    out: &mut PathOf<C>,
    v: (C, C),
    d1: (i64, i64),
    d2: (i64, i64),
    half: i64,
    kind: Join,
    disc: Option<&[(C, C)]>,
) {
    if let (Join::Round, Some(disc)) = (kind, disc) {
        push_disc(out, disc, v);
        return;
    }
    let cross = i128::from(d1.0) * i128::from(d2.1) - i128::from(d1.1) * i128::from(d2.0);
    if cross == 0 {
        return;
    }
    let sign = if cross > 0 { -1 } else { 1 };
    let a = add(v, normal(d1, half * sign));
    let b = add(v, normal(d2, half * sign));
    let limit = match kind {
        Join::Miter(limit) => limit,
        Join::Round | Join::Bevel => 0,
    };
    match miter(d1, d2, half, limit) {
        Some(m) => out.push_positive(&[v, a, add(v, m), b]),
        None => out.push_positive(&[v, a, b]),
    }
}

/// `a · b` of two u128 values as its high and low words.
fn mul_wide(a: u128, b: u128) -> (u128, u128) {
    const MASK: u128 = (1 << 64) - 1;
    let (a0, a1) = (a & MASK, a >> 64);
    let (b0, b1) = (b & MASK, b >> 64);
    let (ll, lh, hl, hh) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
    let mid = (ll >> 64) + (lh & MASK) + (hl & MASK);
    let lo = (ll & MASK) | ((mid & MASK) << 64);
    let hi = hh + (lh >> 64) + (hl >> 64) + (mid >> 64);
    (hi, lo)
}

/// Whether the miter of the join between directions with the dot product
/// `dot` and the product of lengths `lens` is within the limit, the Q32.32
/// raw value of `M`: `M² · (lens + dot) ≥ 2 · lens`, compared exactly in
/// integers with `M²` as `raw²`, which is `M²` times 2^64
/// (docs/adr/0027). With `M` 10, this is `100 · dot + 98 · lens ≥ 0`.
fn within_miter_limit(dot: i128, lens: i128, limit: i64) -> bool {
    let sum = lens + dot;
    if sum < 0 {
        return false;
    }
    let squared = u128::from(limit.unsigned_abs()) * u128::from(limit.unsigned_abs());
    let lens = lens as u128;
    mul_wide(squared, sum as u128) >= (lens >> 63, lens << 65)
}

/// The offset of the miter point of the join between the directions `d1`
/// and `d2` from its vertex, or `None` for a bevel: when the directions
/// are parallel or the miter ratio is past the limit.
fn miter(d1: (i64, i64), d2: (i64, i64), half: i64, limit: i64) -> Option<(i64, i64)> {
    let cross = i128::from(d1.0) * i128::from(d2.1) - i128::from(d1.1) * i128::from(d2.0);
    if cross == 0 {
        return None;
    }
    let sign = if cross > 0 { -1 } else { 1 };
    let n1 = normal(d1, half * sign);
    let n2 = normal(d2, half * sign);
    let dot = i128::from(d1.0) * i128::from(d2.0) + i128::from(d1.1) * i128::from(d2.1);
    let len2 = |d: (i64, i64)| {
        (i128::from(d.0) * i128::from(d.0) + i128::from(d.1) * i128::from(d.1)) as u128
    };
    let lens = isqrt(len2(d1).saturating_mul(len2(d2))) as i128;
    // The miter ratio 1 / sin(phi / 2) is at most M if (1 − cos phi) · M² ≥ 2,
    // where cos phi = −dot / lens.
    let within_limit = within_miter_limit(dot, lens, limit);
    let det = i128::from(n1.0) * i128::from(n2.1) - i128::from(n1.1) * i128::from(n2.0);
    if !within_limit || det == 0 {
        return None;
    }
    // m = half (N1 + N2) / (1 + cos θ), from the directions shifted under
    // 2^28 and their lengths to 2^−32 (docs/adr/0023).
    let (e1, e2) = (under_2_28(d1), under_2_28(d2));
    let length = |e: (i128, i128)| isqrt(((e.0 * e.0 + e.1 * e.1) as u128) << 64) as i128;
    let (l1, l2) = (length(e1), length(e2));
    let sign = i128::from(sign);
    let (p1, p2) = ((-sign * e1.1, sign * e1.0), (-sign * e2.1, sign * e2.0));
    let den = l1 * l2 + ((e1.0 * e2.0 + e1.1 * e2.1) << 64);
    if den <= 0 {
        return None;
    }
    let den = div_round(den, 1 << 32);
    let half = i128::from(half);
    let part = |a: i128, b: i128| -> Option<i64> {
        let sum = a * l2 + b * l1;
        // A half width of user space may be too large for the product in
        // i128 (docs/adr/0027): the sum and the divisor then lose the
        // same low bits. A half width of device space is under 2^27 and
        // never does.
        let bits = |v: i128| 128 - v.unsigned_abs().leading_zeros();
        let shift = (bits(half) + bits(sum)).saturating_sub(126);
        let (sum, den) = (sum >> shift, den >> shift);
        if den <= 0 {
            return None;
        }
        i64::try_from(div_round(half * sum, den)).ok()
    };
    Some((part(p1.0, p2.0)?, part(p1.1, p2.1)?))
}

/// A direction shifted right until its components are under 2^28.
fn under_2_28(d: (i64, i64)) -> (i128, i128) {
    let bits = 64 - (d.0.unsigned_abs() | d.1.unsigned_abs()).leading_zeros();
    let shift = bits.saturating_sub(28);
    (i128::from(d.0 >> shift), i128::from(d.1 >> shift))
}

/// The outline of the stroke of a path, `half` units on each side, with
/// butt caps and miter joins (limit 10), as positive polygons to fill with
/// the nonzero rule.
pub fn stroke(path: &Path, half: i64) -> Path {
    let mut out = Path::new();
    stroke_into(path, half, &mut out);
    out
}

/// Adds the polygons of [`stroke`] to `out`.
pub fn stroke_into(path: &Path, half: i64, out: &mut Path) {
    let style = Stroke {
        half,
        cap: Cap::Butt,
        join: MITER_10,
        dash: &[],
        phase: 0,
        flatness: FLATNESS,
    };
    path.subpaths()
        .for_each(|s| stroke_polyline(s.points, s.closed, &style, None, (false, false), out));
}

/// Adds the polygons of the stroke of one polyline to `out`: the
/// quadrilateral of each segment, then the joins between the segments
/// (and, when it is closed, the join at its start), then, when it is open
/// and `disc` is the disc of round caps, the disc at each end that `caps`
/// asks for. With square caps, the first and the last segment of an open
/// polyline reach `half` further along their directions at the ends that
/// `caps` asks for (docs/adr/0027). Repeated points make no segment; a
/// polyline with no segment adds nothing.
fn stroke_polyline<C: Coord>(
    points: &[(C, C)],
    closed: bool,
    style: &Stroke,
    disc: Option<&[(C, C)]>,
    caps: (bool, bool),
    out: &mut PathOf<C>,
) {
    let half = style.half;
    // The segments between the points, without the repeated points,
    // and the segment back to the start of a closed subpath.
    let open = points
        .windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| a != b);
    if open.clone().next().is_none() {
        return;
    }
    let (first, last) = (points[0], points[points.len() - 1]);
    let closing = (closed && first != last).then_some((last, first));
    let segments = open.chain(closing);
    let square = (style.cap == Cap::Square && !closed).then(|| segments.clone().count());
    segments.clone().enumerate().for_each(|(i, (a, b))| {
        let d = direction(a, b);
        let n = normal(d, half);
        let (a, b) = match square {
            Some(count) => {
                let reach = along(d, half);
                (
                    if i == 0 && caps.0 {
                        add(a, neg(reach))
                    } else {
                        a
                    },
                    if i + 1 == count && caps.1 {
                        add(b, reach)
                    } else {
                        b
                    },
                )
            }
            None => (a, b),
        };
        out.push_positive(&[add(a, n), add(b, n), add(b, neg(n)), add(a, neg(n))]);
    });
    let joins = segments.clone().zip(segments.clone().skip(1));
    let around = segments
        .clone()
        .nth(1)
        .and(closed.then_some(()))
        .and_then(|()| segments.clone().last().zip(segments.clone().next()));
    joins.chain(around).for_each(|(p, q)| {
        join(
            out,
            p.1,
            direction(p.0, p.1),
            direction(q.0, q.1),
            half,
            style.join,
            disc,
        )
    });
    if let Some(disc) = disc
        && style.cap == Cap::Round
        && !closed
    {
        if caps.0 {
            push_disc(out, disc, first);
        }
        if caps.1 {
            push_disc(out, disc, last);
        }
    }
}

/// Adds the disc, a positive polygon around the origin, moved to `center`.
fn push_disc<C: Coord>(out: &mut PathOf<C>, disc: &[(C, C)], center: (C, C)) {
    out.starts.push((out.points.len(), true));
    out.points
        .extend(disc.iter().map(|&(x, y)| add(center, (x.wide(), y.wide()))));
}

/// The style of the stroke of a page's path (docs/adr/0025, 0027): half
/// the width, the caps, the joins, and the dash array with its phase, the
/// phase within the period, in the units of the coordinates. In device
/// space, the half width is in device units, the dashes in units of 2^−16
/// device units, both scaled to the device already, and the flatness of
/// the discs is [`FLATNESS`]. In user space, every length is in units of
/// 2^−32, and the flatness is the one of its curves. An empty array is a
/// solid line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke<'a> {
    pub half: i64,
    pub cap: Cap,
    pub join: Join,
    pub dash: &'a [i64],
    pub phase: i64,
    pub flatness: i64,
}

/// The units of the lengths of the dashes in one device unit (1/256 pixel).
pub const DASH_UNIT: i64 = 1 << 16;

/// The buffers of the strokes of a page, kept between them (docs/adr/0013):
/// the disc of the round caps and joins, and the points of one dash.
pub type StrokeScratch = StrokeScratchOf<i32>;

/// [`StrokeScratch`] for coordinates in `C`.
#[derive(Clone, Debug)]
pub struct StrokeScratchOf<C> {
    disc: Vec<(C, C)>,
    piece: Vec<(C, C)>,
}

impl<C> Default for StrokeScratchOf<C> {
    fn default() -> StrokeScratchOf<C> {
        StrokeScratchOf {
            disc: Vec::new(),
            piece: Vec::new(),
        }
    }
}

/// The factor of the distance of the control points of a quarter circle
/// from its ends, `4 (√2 − 1) / 3 ≈ 0.552285`, times 2^16.
const QUARTER_CONTROL: i128 = 36195;

/// The polygon of the disc of a round cap, `half` units around the origin,
/// as a positive polygon (docs/adr/0025): the quarter from (half, 0) to
/// (0, half), a cubic Bézier curve with its control points
/// `half · 36195 / 65536` from its ends, flattened as the curves of a path
/// are, then its reflections in the axes, so that the disc is symmetric
/// in the axes and the diagonals. `half` is below 2^31.
pub fn disc_into(half: i64, out: &mut Vec<Point>) {
    disc_flat_into(half, FLATNESS, out);
}

/// [`disc_into`] in the units of `C`, with the flatness of its curves
/// (docs/adr/0027). `half` is below 2^62.
pub fn disc_flat_into<C: Coord>(half: i64, flatness: i64, out: &mut Vec<(C, C)>) {
    out.clear();
    let h = C::narrow(half);
    let k = C::narrow(div_round(i128::from(half) * QUARTER_CONTROL, 65536) as i64);
    let zero = C::narrow(0);
    out.push((h, zero));
    flatten_plain_into((h, zero), (h, k), (k, h), (zero, h), flatness, |p| {
        out.push(p)
    });
    let flip = |v: C| C::narrow(-v.wide());
    let n = out.len();
    // From (0, half) to (−half, 0), to (0, −half), and back to (half, 0).
    (0..n - 1).rev().for_each(|i| {
        let (x, y) = out[i];
        out.push((flip(x), y));
    });
    (1..n).for_each(|i| {
        let (x, y) = out[i];
        out.push((flip(x), flip(y)));
    });
    (1..n - 1).rev().for_each(|i| {
        let (x, y) = out[i];
        out.push((x, flip(y)));
    });
}

/// [`disc_into`] as a new polygon.
pub fn disc(half: i64) -> Vec<Point> {
    let mut out = Vec::new();
    disc_into(half, &mut out);
    out
}

/// The length of a segment in units of 2^−16 device units, rounded down:
/// `isqrt((dx² + dy²) · 2^32)` (docs/adr/0025). In user space, the units
/// of its coordinates: `isqrt(dx² + dy²)` (docs/adr/0027).
pub fn segment_length<C: Coord>(a: (C, C), b: (C, C)) -> i64 {
    let (dx, dy) = delta(a, b);
    let d2 = (i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)) as u128;
    // Most segments are shorter than 256 pixels, where the product fits
    // in u64, whose square root is faster.
    match u32::try_from(d2) {
        Ok(d2) => (u64::from(d2) << C::LENGTH_SHIFT).isqrt() as i64,
        Err(_) => isqrt(d2 << C::LENGTH_SHIFT) as i64,
    }
}

/// The point `at` units of the lengths from `a` on the segment to `b` of
/// `length`: `a + div_round((b − a) · at, length)`, by component.
fn point_at<C: Coord>(a: (C, C), b: (C, C), at: i64, length: i64) -> (C, C) {
    let (dx, dy) = delta(a, b);
    let part = |d: i64| div_round(i128::from(d) * i128::from(at), i128::from(length)) as i64;
    add(a, (part(dx), part(dy)))
}

/// Where a dash array is in its cycle: the element and the length left in
/// it. An array of an odd number of elements is its double
/// (docs/adr/0025); the elements at even indices are drawn.
struct Dashes<'a> {
    dash: &'a [i64],
    cycle: usize,
    /// The sum of the elements of the cycle.
    period: i128,
    index: usize,
    left: i64,
}

impl<'a> Dashes<'a> {
    /// The dash array `phase` into its cycle; the phase is within the
    /// period, and the array has an element above 0.
    fn start(dash: &'a [i64], phase: i64) -> Dashes<'a> {
        let cycle = if dash.len() % 2 == 1 {
            2 * dash.len()
        } else {
            dash.len()
        };
        let period =
            dash.iter().map(|&l| i128::from(l)).sum::<i128>() * (cycle / dash.len()) as i128;
        let mut dashes = Dashes {
            dash,
            cycle,
            period,
            index: 0,
            left: dash[0],
        };
        // Elements the phase passes whole are skipped; a phase of 0 starts
        // at the first, even one of length 0.
        if phase > 0 {
            dashes.advance(phase);
        }
        dashes
    }

    fn on(&self) -> bool {
        self.index.is_multiple_of(2)
    }

    fn next(&mut self) {
        self.index = (self.index + 1) % self.cycle;
        self.left = self.dash[self.index % self.dash.len()];
    }

    /// Moves `length` along the cycle: an element that ends within it, or
    /// exactly at its end, is passed. Whole cycles come back to the same
    /// place, so only the rest of the length is walked, within one cycle.
    fn advance(&mut self, length: i64) {
        let mut length = (i128::from(length) % self.period) as i64;
        while length >= self.left {
            length -= self.left;
            self.next();
        }
        self.left -= length;
    }
}

/// Cuts a polyline by the dash array of `style`, from the array's start
/// moved by the phase, and calls `emit(points, caps)` with each dash that
/// is drawn: its ends and the vertices between them, and whether its
/// start and its end get a cap (docs/adr/0025). A dash of no length is
/// two equal points. A segment whose ends are in one region beyond
/// `frame` only moves along the array: the dash through its start ends
/// there without a cap, and the dash through its end starts there without
/// one; both are in the region, where no pixel changes. In a closed
/// polyline the segment back to the start is dashed as the others, and the
/// last dash is not joined with the first.
fn for_each_dash<C: Coord>(
    points: &[(C, C)],
    closed: bool,
    style: &Stroke,
    outside: impl Fn((C, C), (C, C)) -> bool,
    piece: &mut Vec<(C, C)>,
    mut emit: impl FnMut(&[(C, C)], (bool, bool)),
) {
    let (first, last) = (points[0], points[points.len() - 1]);
    let closing = (closed && first != last).then_some((last, first));
    let segments = points.windows(2).map(|w| (w[0], w[1])).chain(closing);
    let mut dashes = Dashes::start(style.dash, style.phase);
    piece.clear();
    let mut capped = true;
    if dashes.on() {
        piece.push(first);
    }
    segments.for_each(|(a, b)| {
        let length = segment_length(a, b);
        if outside(a, b) {
            if dashes.on() && !piece.is_empty() {
                emit(piece, (capped, false));
            }
            piece.clear();
            dashes.advance(length);
            capped = false;
            if dashes.on() {
                piece.push(b);
            }
            return;
        }
        let mut at = 0;
        loop {
            if dashes.left > length - at {
                // The element goes on past b, a vertex of its dash.
                dashes.left -= length - at;
                if dashes.on() {
                    piece.push(b);
                }
                break;
            }
            at += dashes.left;
            let p = if at == length {
                b
            } else {
                point_at(a, b, at, length)
            };
            if dashes.on() {
                piece.push(p);
                emit(piece, (capped, true));
                piece.clear();
            }
            dashes.next();
            capped = true;
            if dashes.on() {
                piece.push(p);
            }
            if at == length {
                break;
            }
        }
    });
    // The dash that is on at the end, if it has a length: one of no length
    // that starts exactly at the end is not drawn.
    if dashes.on() && piece.len() > 1 {
        emit(piece, (capped, true));
    }
}

/// The outline of the stroke of a page's path in the style, as positive
/// polygons to fill with the nonzero rule (docs/adr/0025), as
/// [`stroke_styled_into`] gives it.
pub fn stroke_styled(path: &Path, style: &Stroke, frame: &Frame) -> Path {
    let mut out = Path::new();
    stroke_styled_into(path, style, frame, &mut StrokeScratch::default(), &mut out);
    out
}

/// Adds the polygons of the stroke of a page's path to `out`: those of
/// [`stroke_into`], with the disc of a round cap at the ends of each open
/// subpath and of a round join at each vertex, and each subpath cut by the
/// dash array into dashes stroked as open subpaths (docs/adr/0025,
/// docs/adr/0027). The disc is made once and moved to each end. A subpath
/// of one point draws nothing; a closed one, or one whose points are all
/// the same, draws the disc with round caps when the dash array is on at
/// its start (ISO 32000-1 8.5.3.2). The frame is the one of the margin of
/// the stroke, beyond which a dashed segment only moves along the array.
pub fn stroke_styled_into<C: Coord>(
    path: &PathOf<C>,
    style: &Stroke,
    frame: &Frame,
    scratch: &mut StrokeScratchOf<C>,
    out: &mut PathOf<C>,
) {
    let StrokeScratchOf { disc, piece } = scratch;
    let round = (style.cap == Cap::Round || style.join == Join::Round).then(|| {
        disc_flat_into(style.half, style.flatness, disc);
        disc.as_slice()
    });
    let round_cap = round.filter(|_| style.cap == Cap::Round);
    path.subpaths().for_each(|s| {
        if crate::stop::requested() {
            return;
        }
        let points = s.points;
        if points.iter().all(|&p| p == points[0]) {
            let on = style.dash.is_empty() || Dashes::start(style.dash, style.phase).on();
            if let Some(disc) = round_cap
                && (s.closed || points.len() > 1)
                && on
            {
                push_disc(out, disc, points[0]);
            }
        } else if style.dash.is_empty() {
            stroke_polyline(points, s.closed, style, round, (true, true), out);
        } else {
            for_each_dash(
                points,
                s.closed,
                style,
                |a, b| frame.holds_segment(a, b),
                piece,
                |dash, caps| {
                    if dash.iter().all(|&p| p == dash[0]) {
                        // A dash of no length is a disc with round caps.
                        if let Some(disc) = round_cap
                            && caps.0
                            && caps.1
                        {
                            push_disc(out, disc, dash[0]);
                        }
                    } else {
                        stroke_polyline(dash, false, style, round, caps, out);
                    }
                },
            );
        }
    });
}

/// Cuts the centerline in user space, then strokes the transformed pieces
/// in device space. Phase and gaps therefore follow the unscaled path.
pub(crate) fn stroke_mapped_hairline(
    user_path: &PathOf<i64>,
    style: &Stroke,
    frame: &Frame,
    user_scratch: &mut StrokeScratchOf<i64>,
    out: &mut Path,
    map: impl Fn((i64, i64)) -> crate::error::Result<Point>,
) -> crate::error::Result<()> {
    let disc = (style.cap == Cap::Round || style.join == Join::Round).then(|| disc(style.half));
    let mut mapped = Vec::new();
    for subpath in user_path.subpaths() {
        let points = subpath.points;
        // Validate even the vertices that are outside the painting frame.
        for &point in points {
            map(point)?;
        }
        let mut draw = |piece: &[(i64, i64)], closed, caps: (bool, bool)| {
            mapped.clear();
            for &p in piece {
                mapped.push(map(p)?);
            }
            if mapped.iter().all(|&p| p == mapped[0]) {
                if let Some(circle) = disc.as_deref()
                    && style.cap == Cap::Round
                    && (closed || mapped.len() > 1)
                    && caps.0
                    && caps.1
                {
                    push_disc(out, circle, mapped[0]);
                }
            } else {
                stroke_polyline(&mapped, closed, style, disc.as_deref(), caps, out);
            }
            Ok(())
        };
        if style.dash.is_empty() || points.iter().all(|&p| p == points[0]) {
            if style.dash.is_empty() || Dashes::start(style.dash, style.phase).on() {
                draw(points, subpath.closed, (true, true))?;
            }
        } else {
            let closing = subpath.closed.then(|| (*points.last().unwrap(), points[0]));
            if points
                .windows(2)
                .map(|w| (w[0], w[1]))
                .chain(closing)
                .any(|(a, b)| {
                    let dx = i128::from(b.0) - i128::from(a.0);
                    let dy = i128::from(b.1) - i128::from(a.1);
                    dx * dx + dy * dy > i128::from(i64::MAX).pow(2)
                })
            {
                return Err(crate::error::Error::new(
                    "stroke outside the range of coordinates",
                ));
            }
            let mut result = Ok(());
            for_each_dash(
                points,
                subpath.closed,
                style,
                |a, b| match (map(a), map(b)) {
                    (Ok(a), Ok(b)) => frame.holds_segment(a, b),
                    _ => false,
                },
                &mut user_scratch.piece,
                |piece, caps| {
                    if result.is_ok() {
                        result = draw(piece, false, caps);
                    }
                },
            );
            result?;
        }
    }
    Ok(())
}

/// `c` over `p` with opacity `a`, rounded: `(c a + p (255 − a) + 127) / 255`.
pub fn composite(c: u8, a: u8, p: u8) -> u8 {
    let (c, a, p) = (u32::from(c), u32::from(a), u32::from(p));
    ((c * a + p * (255 - a) + 127) / 255) as u8
}

/// An RGB image, 8 bits per channel, white at first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![255; width * height * 3],
        }
    }

    /// Makes the canvas `width` × `height` and white, in its buffer.
    pub fn reset(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize(width * height * 3, 255);
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 3;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }

    /// Composites a color over the pixels of a coverage.
    pub fn paint(&mut self, coverage: &[(usize, usize, u8)], rgb: [u8; 3]) {
        coverage
            .iter()
            .for_each(|&(x, y, a)| self.paint_pixel(x, y, a, rgb));
    }

    /// Composites a color over one pixel with opacity `a`.
    pub fn paint_pixel(&mut self, x: usize, y: usize, a: u8, rgb: [u8; 3]) {
        let i = (y * self.width + x) * 3;
        paint_bytes(&mut self.pixels[i..i + 3], a, rgb);
    }

    /// Fills a path with a color, compositing the pixels directly from the
    /// `(i32, i32)` dense grid when within limits, or falling back to the
    /// `i64` sparse path; the same pixels as [`Canvas::paint`] of the coverage.
    pub fn fill(&mut self, path: &Path, rule: FillRule, rgb: [u8; 3], scratch: &mut Scratch) {
        debug_assert_eq!(scratch.scan, Scan::Coverage, "a plate has no canvas");
        let timer = crate::profile::DetailTimer::start();
        let (width, height) = (self.width, self.height);
        // Black, the color of most fills, has no term of its own: the
        // products c · a are 0.
        let black = rgb == [0, 0, 0];
        let Scratch {
            cells,
            grid,
            spans,
            pixels,
            alphas,
            canvas_fill_ns,
            ..
        } = scratch;
        match build_dense_grid(path, width, height, grid, spans) {
            DenseGrid::Empty => {}
            DenseGrid::Ready { row0, col0, cols } => {
                if black {
                    fill_dense_direct::<true>(
                        &mut self.pixels,
                        width,
                        grid,
                        spans,
                        row0,
                        col0,
                        cols,
                        rule,
                        rgb,
                    );
                } else {
                    fill_dense_direct::<false>(
                        &mut self.pixels,
                        width,
                        grid,
                        spans,
                        row0,
                        col0,
                        cols,
                        rule,
                        rgb,
                    );
                }
            }
            DenseGrid::Sparse => {
                visit_sparse_rows(
                    path,
                    rule,
                    (width, height),
                    cells,
                    pixels,
                    alphas,
                    |y, x0, row_alphas| {
                        let run = &mut self.pixels[(y * width + x0) * 3..][..row_alphas.len() * 3];
                        if black {
                            paint_run(run, row_alphas, paint_black);
                        } else {
                            paint_run(run, row_alphas, |p, a| paint_bytes(p, a, rgb));
                        }
                    },
                );
            }
        }
        timer.finish_into(canvas_fill_ns);
    }

    /// [`Canvas::fill`] within a clip: the opacity of each pixel is
    /// `div_round(a × c, 255)` of its coverage and its clip
    /// (docs/adr/0027). The pixels outside the box of the clip are left.
    pub fn fill_within(
        &mut self,
        path: &Path,
        rule: FillRule,
        rgb: [u8; 3],
        scratch: &mut Scratch,
        clip: &Clip,
    ) {
        if clip.is_empty() {
            return;
        }
        let timer = crate::profile::DetailTimer::start();
        let (width, height) = (self.width, self.height);
        visit_rows(path, rule, width, height, scratch, |y, x0, alphas| {
            let Some((range, clips)) = clip.span(y, x0, x0 + alphas.len()) else {
                return;
            };
            let run = &mut self.pixels[(y * width + range.start) * 3..][..range.len() * 3];
            run.as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(&alphas[range.start - x0..range.end - x0])
                .zip(clips)
                .for_each(|((p, &a), &c)| paint_bytes(p, mul_alpha(a, c), rgb));
        });
        timer.finish_into(&mut scratch.canvas_fill_ns);
    }
}

/// The opacities of the pixels that one object paints on a canvas of its
/// own, before the object is composited with transparency
/// (docs/adr/0073). Where the object paints a pixel again, the new paint is
/// composited over the old one, or, for the glyphs of a text object in
/// knockout (`union`), the larger opacity is kept with its color.
#[derive(Clone, Debug, Default)]
pub struct Capture {
    alpha: Vec<u8>,
    width: usize,
    union: bool,
    /// The box of the pixels painted, `(x0, y0, x1, y1)`, the ends excluded.
    bounds: Option<(usize, usize, usize, usize)>,
}

impl Capture {
    /// A capture of a `width` × `height` canvas that holds nothing.
    pub fn new(width: usize, height: usize) -> Capture {
        Capture {
            alpha: vec![0; width * height],
            width,
            union: false,
            bounds: None,
        }
    }

    /// Whether the capture is for a canvas of this size.
    pub fn fits(&self, width: usize, height: usize) -> bool {
        self.width == width && self.alpha.len() == width * height
    }

    pub fn set_union(&mut self, union: bool) {
        self.union = union;
    }

    pub fn bounds(&self) -> Option<(usize, usize, usize, usize)> {
        self.bounds
    }

    /// The opacity of a pixel.
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.alpha[y * self.width + x]
    }

    /// Forgets the pixels painted.
    pub fn clear(&mut self) {
        if let Some((x0, y0, x1, y1)) = self.bounds.take() {
            (y0..y1).for_each(|y| self.alpha[y * self.width + x0..y * self.width + x1].fill(0));
        }
    }

    /// Paints a pixel of the canvas with color `rgb` and opacity `a`.
    pub fn paint_pixel(&mut self, canvas: &mut Canvas, x: usize, y: usize, a: u8, rgb: [u8; 3]) {
        if a == 0 {
            return;
        }
        let i = y * self.width + x;
        let old = self.alpha[i];
        let p = &mut canvas.pixels[i * 3..i * 3 + 3];
        if old == 0 || self.union && a > old {
            p.copy_from_slice(&rgb);
            self.alpha[i] = a;
        } else if !self.union {
            // The new paint over the old: opacity a + o (1 − a), color
            // (c a + p o (1 − a)) / that, in units of 1/255².
            let (a, o) = (u32::from(a), u32::from(old));
            let total = a * 255 + o * (255 - a);
            (0..3).for_each(|k| {
                let n = u32::from(rgb[k]) * a * 255 + u32::from(p[k]) * o * (255 - a);
                p[k] = ((n + total / 2) / total) as u8;
            });
            self.alpha[i] = ((total + 127) / 255) as u8;
        }
        self.bounds = Some(match self.bounds {
            None => (x, y, x + 1, y + 1),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)),
        });
    }

    /// Fills a path as [`Canvas::fill_within`] does, the clip if there is
    /// one, painting the pixels with [`Capture::paint_pixel`].
    pub fn fill(
        &mut self,
        canvas: &mut Canvas,
        path: &Path,
        rule: FillRule,
        rgb: [u8; 3],
        scratch: &mut Scratch,
        clip: Option<&Clip>,
    ) {
        if clip.is_some_and(Clip::is_empty) {
            return;
        }
        let timer = crate::profile::DetailTimer::start();
        let (width, height) = (canvas.width, canvas.height);
        visit_rows(path, rule, width, height, scratch, |y, x0, alphas| {
            alphas.iter().enumerate().for_each(|(k, &a)| {
                let x = x0 + k;
                let a = clip.map_or(a, |c| mul_alpha(a, c.value(x, y)));
                self.paint_pixel(canvas, x, y, a, rgb);
            });
        });
        timer.finish_into(&mut scratch.canvas_fill_ns);
    }
}

/// Paints a pixel of a canvas, or of the capture of its object when there
/// is one (docs/adr/0073).
pub fn paint_on(
    canvas: &mut Canvas,
    capture: Option<&mut Capture>,
    x: usize,
    y: usize,
    a: u8,
    rgb: [u8; 3],
) {
    match capture {
        Some(capture) => capture.paint_pixel(canvas, x, y, a, rgb),
        None => canvas.paint_pixel(x, y, a, rgb),
    }
}

/// Composites dense-grid rows directly into `pixels` without an intermediate `alphas` buffer.
#[allow(clippy::too_many_arguments)]
fn fill_dense_direct<const BLACK: bool>(
    pixels: &mut [u8],
    width: usize,
    grid: &mut [(i32, i32)],
    spans: &[(i64, i64)],
    row0: i64,
    col0: i64,
    cols: i64,
    rule: FillRule,
    rgb: [u8; 3],
) {
    let w = width as i64;
    let left = i64::from(col0 < 0);
    grid.chunks_mut(cols as usize)
        .zip(spans.iter())
        .zip(row0..)
        .filter(|((_, span), _)| span.0 <= span.1)
        .for_each(|((slots, &(lo, hi)), row)| {
            let first = lo.max(left);
            let mut cover: i64 = slots[lo as usize..first as usize]
                .iter()
                .map(|&(c, _)| i64::from(c))
                .sum();
            let row_base = row as usize * width * 3;
            if first <= hi {
                let x0 = (col0 + first) as usize;
                let run_len = (hi - first + 1) as usize;
                let run = &mut pixels[row_base + x0 * 3..][..run_len * 3];
                for (p, &(c, area)) in run
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(&slots[first as usize..=hi as usize])
                {
                    cover += i64::from(c);
                    let a = alpha(cover * 2 * ONE64 - i64::from(area), rule);
                    if BLACK {
                        paint_black(p, a);
                    } else {
                        paint_bytes(p, a, rgb);
                    }
                }
            }
            slots[lo as usize..=hi as usize].fill((0, 0));
            let a = alpha(cover * 2 * ONE64, rule);
            let tail = col0 + hi + 1;
            if a > 0 && tail < w {
                let tail_run = &mut pixels[row_base + tail as usize * 3..row_base + width * 3];
                if a == 255 {
                    if BLACK {
                        tail_run.fill(0);
                    } else {
                        tail_run
                            .as_chunks_mut::<3>()
                            .0
                            .iter_mut()
                            .for_each(|p| *p = rgb);
                    }
                } else {
                    for p in tail_run.as_chunks_mut::<3>().0.iter_mut() {
                        if BLACK {
                            paint_black(p, a);
                        } else {
                            paint_bytes(p, a, rgb);
                        }
                    }
                }
            }
        });
}

/// Paints the pixels of `run`, three bytes each, with the opacities.
fn paint_run(run: &mut [u8], alphas: &[u8], paint: impl Fn(&mut [u8], u8)) {
    run.as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(alphas)
        .for_each(|(p, &a)| paint(p, a));
}

/// Composites a color over the three bytes of a pixel with opacity `a`. An
/// opacity of 0 leaves the pixel: (p · 255 + 127) / 255 = p.
fn paint_bytes(p: &mut [u8], a: u8, rgb: [u8; 3]) {
    let [r, g, b] = p else { return };
    // An opaque pixel is the color: (c · 255 + 127) / 255 = c.
    match a {
        0 => {}
        255 => (*r, *g, *b) = (rgb[0], rgb[1], rgb[2]),
        a => {
            *r = composite(rgb[0], a, *r);
            *g = composite(rgb[1], a, *g);
            *b = composite(rgb[2], a, *b);
        }
    }
}

/// [`paint_bytes`] with black: `composite(0, a, p)` is `(p (255 − a) + 127) / 255`.
fn paint_black(p: &mut [u8], a: u8) {
    let [r, g, b] = p else { return };
    let over = |p: u8| ((u32::from(p) * (255 - u32::from(a)) + 127) / 255) as u8;
    match a {
        0 => {}
        255 => (*r, *g, *b) = (0, 0, 0),
        _ => (*r, *g, *b) = (over(*r), over(*g), over(*b)),
    }
}

mod centers;

#[cfg(test)]
mod reference;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reference_tests;

#[cfg(test)]
mod miter_tests;

#[cfg(test)]
mod outside_tests;

#[cfg(test)]
mod stroke_tests;
