//! The plates of a RIP job: whole pixels by their centers, without losing
//! what lies between the centers (docs/adr/0151).
//!
//! A path is cut by the lines through the centers of the rows and of the
//! columns of the plate. What is inside on such a line is a list of
//! intervals, which paint the pixels whose centers they hold, or the pixel
//! of their middle if they hold none. The places on a line are exact
//! fractions, so that two edges through one point meet there, whatever
//! their slopes.
//!
//! Only the crossings are kept, so that the memory and the time follow the
//! length of the outlines, in pixels, and not the size of the plate; and the
//! pixels are kept as runs, so that they do not follow the painted area.

use super::{Carry, FillRule, ONE64, Path, Point, Subpath};
use std::cmp::Ordering;

/// Half a pixel: from a line of the grid to the centers after it.
const HALF: i64 = ONE64 / 2;

/// A place on a line: `floor + rem / den` units of 1/256 pixel, with
/// `rem < den`. The differences of coordinates, which `den` is one of, are
/// under 2^32, so the products of `cmp` fit in u64.
#[derive(Clone, Copy, Debug)]
struct Place {
    floor: i32,
    rem: u32,
    den: u32,
}

impl Place {
    /// The place of a whole number of units, or the last one that a path
    /// reaches if the number is beyond it.
    fn whole(units: i64) -> Place {
        Place {
            floor: units.min(i32::MAX.into()) as i32,
            rem: 0,
            den: 1,
        }
    }

    /// The pixel that holds the place.
    fn pixel(self) -> i64 {
        i64::from(self.floor).div_euclid(ONE64)
    }

    /// The first pixel whose center is not before the place.
    fn next_center(self) -> i64 {
        let ceil = i64::from(self.floor) + i64::from(self.rem > 0);
        first_line(ceil)
    }

    /// The pixel that holds the middle of two places.
    fn middle(self, other: Place) -> i64 {
        let (r0, d0) = (u128::from(self.rem), u128::from(self.den));
        let (r1, d1) = (u128::from(other.rem), u128::from(other.den));
        let carry = r0 * d1 + r1 * d0 >= d0 * d1;
        let sum = i64::from(self.floor) + i64::from(other.floor) + i64::from(carry);
        sum.div_euclid(2 * ONE64)
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Place) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Place {}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Place) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Place) -> Ordering {
        self.floor.cmp(&other.floor).then_with(|| {
            let scaled = |p: &Place, den: u32| u64::from(p.rem) * u64::from(den);
            scaled(self, other.den).cmp(&scaled(other, self.den))
        })
    }
}

/// A segment across a center line, at a place, in a direction.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    line: i32,
    at: Place,
    winding: i32,
}

/// The pixels from the column `from` to before `to` of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    row: i32,
    from: i32,
    to: i32,
}

/// The buffers of the scan, kept between the fills of a page.
#[derive(Clone, Debug, Default)]
pub(super) struct Buffers {
    /// The crossings with the center lines of the rows.
    rows: Vec<Crossing>,
    /// Those with the center lines of the columns.
    columns: Vec<Crossing>,
    runs: Vec<Run>,
    /// The pixels of the subpaths that cross no center line.
    points: Vec<Run>,
    opaque: Vec<u8>,
}

/// The direction of the center lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Row,
    Column,
}

/// The first line whose center is at `units` or after it.
fn first_line(units: i64) -> i64 {
    (units + HALF - 1).div_euclid(ONE64)
}

/// Whether the subpath can paint a pixel: one point does if it is closed.
pub(super) fn paints(subpath: &Subpath) -> bool {
    subpath.points.len() > 1 || subpath.closed
}

/// The least and the largest coordinates of some points.
fn bounds(points: &[Point]) -> (Point, Point) {
    points.iter().fold(
        ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN)),
        |(lo, hi), &(x, y)| ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y))),
    )
}

/// Adds the crossings of the closed polygon with the first `lines` center
/// lines. A segment holds the line through its lower end and not the one
/// through its upper end, so that two segments with a common end cross once.
fn cross(points: &[Point], axis: Axis, lines: i64, out: &mut Vec<Crossing>) {
    // The place along the lines, and the place across them.
    let turn = |(x, y): Point| match axis {
        Axis::Row => (i64::from(x), i64::from(y)),
        Axis::Column => (i64::from(y), i64::from(x)),
    };
    let mut edge = |a: Point, b: Point| {
        let (a, b) = (turn(a), turn(b));
        let (lo, hi, winding) = if a.1 <= b.1 { (a, b, 1) } else { (b, a, -1) };
        let (first, last) = (first_line(lo.1).max(0), first_line(hi.1).min(lines));
        if first >= last {
            return;
        }
        // The quotient and the remainder are carried from one line to the
        // next, as the crossings of the coverage are (docs/adr/0019).
        let (run, rise) = (hi.0 - lo.0, hi.1 - lo.1);
        let (mut q, mut r) = i64::product_euclid(run, first * ONE64 + HALF - lo.1, rise);
        let (dq, dr) = (run * ONE64).euclid(rise);
        for line in first..last {
            out.push(Crossing {
                line: line as i32,
                at: Place {
                    floor: (lo.0 + q) as i32,
                    rem: r as u32,
                    den: rise as u32,
                },
                winding,
            });
            (q, r) = (q + dq, r + dr);
            if r >= rise {
                (q, r) = (q + 1, r - rise);
            }
        }
    };
    points.windows(2).for_each(|w| edge(w[0], w[1]));
    edge(points[points.len() - 1], points[0]);
}

/// The order of the crossings of closed polygons along their lines.
fn by_place(a: &Crossing, b: &Crossing) -> Ordering {
    a.line.cmp(&b.line).then_with(|| a.at.cmp(&b.at))
}

/// The intervals inside some closed polygons on each line, from their sorted
/// crossings. The crossings at one place count together, so no interval is
/// empty, and one that goes on past a place is not cut there.
fn intervals(
    crossings: &[Crossing],
    rule: FillRule,
) -> impl Iterator<Item = (i32, Place, Place)> + '_ {
    let mut winding = 0i64;
    let mut start = None;
    crossings
        .chunk_by(|a, b| by_place(a, b).is_eq())
        .filter_map(move |here| {
            winding += here.iter().map(|c| i64::from(c.winding)).sum::<i64>();
            let inside = match rule {
                FillRule::NonZero => winding != 0,
                FillRule::EvenOdd => winding % 2 != 0,
            };
            let Crossing { line, at, .. } = here[0];
            match (start, inside) {
                (None, true) => {
                    start = Some(at);
                    None
                }
                (Some(from), false) => {
                    start = None;
                    Some((line, from, at))
                }
                _ => None,
            }
        })
}

/// A run of one pixel at a place along a line of the axis.
fn pixel(axis: Axis, line: i32, along: i64) -> Run {
    let (row, from) = match axis {
        Axis::Row => (line, along as i32),
        Axis::Column => (along as i32, line),
    };
    Run {
        row,
        from,
        to: from + 1,
    }
}

/// Adds the pixels of the intervals: on a row, those whose centers they
/// hold; on a row or a column, the one of the middle if they hold none. The
/// centers that an interval of a column holds are those of the rows.
fn fill(crossings: &[Crossing], rule: FillRule, axis: Axis, length: i64, out: &mut Vec<Run>) {
    let (start, end) = (Place::whole(0), Place::whole(length * ONE64));
    for (line, a, b) in intervals(crossings, rule) {
        let (a, b) = (a.max(start), b.min(end));
        if a >= b {
            continue;
        }
        let (from, to) = (a.next_center(), b.next_center());
        if from >= to {
            out.push(pixel(axis, line, a.middle(b)));
        } else if axis == Axis::Row {
            out.push(Run {
                row: line,
                from: from as i32,
                to: to as i32,
            });
        }
    }
}

/// Sorts the runs and joins those that overlap or touch.
fn join(runs: &mut Vec<Run>) {
    // The runs of the rows come in order, and a stable sort keeps the time
    // of what is sorted already.
    runs.sort();
    runs.dedup_by(|next, run| {
        let joined = next.row == run.row && next.from <= run.to;
        if joined {
            run.to = run.to.max(next.to);
        }
        joined
    });
}

/// Whether joined runs hold a pixel, or one of the eight around it.
fn near(runs: &[Run], point: Run) -> bool {
    (point.row - 1..=point.row + 1).any(|row| {
        let i = runs.partition_point(|run| (run.row, run.to) < (row, point.from));
        runs.get(i)
            .is_some_and(|run| run.row == row && run.from <= point.to)
    })
}

/// Calls `visit(y, x, opacities)` with the runs of the pixels of a path on a
/// plate, in the order of the pixels; the opacities are all 255.
pub(super) fn visit(
    path: &Path,
    rule: FillRule,
    (width, height): (usize, usize),
    buffers: &mut Buffers,
    mut visit: impl FnMut(usize, usize, &[u8]),
) {
    let (width, height) = (width as i64, height as i64);
    let Buffers {
        rows,
        columns,
        runs,
        points,
        opaque,
    } = buffers;
    rows.clear();
    columns.clear();
    runs.clear();
    points.clear();
    for subpath in path.subpaths().filter(paints) {
        let (lo, hi) = bounds(subpath.points);
        let beyond = |lo: i32, hi: i32, size: i64| hi < 0 || i64::from(lo) >= size * ONE64;
        if beyond(lo.0, hi.0, width) || beyond(lo.1, hi.1, height) {
            continue;
        }
        let (row0, column0) = (rows.len(), columns.len());
        cross(subpath.points, Axis::Row, height, rows);
        cross(subpath.points, Axis::Column, width, columns);
        let (own_rows, own_columns) = (&mut rows[row0..], &mut columns[column0..]);
        if own_rows.is_empty() && own_columns.is_empty() {
            let middle = |lo: i32, hi: i32| (i64::from(lo) + i64::from(hi)).div_euclid(2 * ONE64);
            let (x, y) = (middle(lo.0, hi.0), middle(lo.1, hi.1));
            if (0..width).contains(&x) && (0..height).contains(&y) {
                points.push(pixel(Axis::Row, y as i32, x));
            }
            continue;
        }
        own_rows.sort_unstable_by(by_place);
        own_columns.sort_unstable_by(by_place);
        // A subpath with no area on any center line is a line of pixels.
        let empty = |crossings: &[Crossing]| intervals(crossings, rule).next().is_none();
        if empty(own_rows) && empty(own_columns) {
            let mut mark = |axis, length, crossings: &[Crossing]| {
                let along = crossings.iter().map(|c| (c.line, c.at.pixel()));
                runs.extend(
                    along
                        .filter(|(_, at)| (0..length).contains(at))
                        .map(|(line, at)| pixel(axis, line, at)),
                );
            };
            mark(Axis::Row, width, own_rows);
            mark(Axis::Column, height, own_columns);
        }
    }
    // Each subpath is in order, which a stable sort merges.
    rows.sort_by(by_place);
    columns.sort_by(by_place);
    fill(rows, rule, Axis::Row, width, runs);
    fill(columns, rule, Axis::Column, height, runs);
    join(runs);
    points.retain(|&point| !near(runs, point));
    if !points.is_empty() {
        runs.append(points);
        join(runs);
    }
    for &Run { row, from, to } in runs.iter() {
        let length = (to - from) as usize;
        if opaque.len() < length {
            opaque.resize(length, 255);
        }
        visit(row as usize, from as usize, &opaque[..length]);
    }
}

#[cfg(test)]
mod tests;
