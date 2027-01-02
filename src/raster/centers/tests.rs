//! The pixels of docs/adr/0151, beside a plain implementation of its rules.

use crate::clip::Clip;
use crate::raster::{FillRule, ONE, Path, Point, Scan, Scratch, stroke, visit_rows};
use std::cmp::Ordering;
use std::collections::BTreeSet;

const SIZE: (usize, usize) = (40, 40);
const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

/// Pixels as (row, column).
type Pixels = BTreeSet<(i64, i64)>;

/// `n / d` pixels.
fn px(n: i32, d: i32) -> i32 {
    n * ONE / d
}

fn add(path: &mut Path, points: &[Point], closed: bool) {
    path.move_to(points[0]);
    points[1..].iter().for_each(|&p| path.line_to(p));
    if closed {
        path.close();
    }
}

fn path(subpaths: &[(&[Point], bool)]) -> Path {
    let mut path = Path::new();
    subpaths
        .iter()
        .for_each(|&(points, closed)| add(&mut path, points, closed));
    path
}

fn corners(x0: i32, y0: i32, x1: i32, y1: i32) -> [Point; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Path {
    path(&[(&corners(x0, y0, x1, y1), true)])
}

/// The pixels of a path, after the checks of the promises of `visit_rows`
/// and of the bounds that a clip relies on.
fn painted_on(path: &Path, rule: FillRule, (width, height): (usize, usize)) -> Pixels {
    let mut scratch = Scratch::scanning(Scan::Centers);
    let mut pixels = Vec::new();
    visit_rows(path, rule, width, height, &mut scratch, |y, x, alphas| {
        assert!(!alphas.is_empty() && x + alphas.len() <= width && y < height);
        assert!(alphas.iter().all(|&a| a == 255), "{path:?}");
        pixels.extend((x..x + alphas.len()).map(|x| (y as i64, x as i64)));
    });
    assert!(pixels.is_sorted_by(|a, b| a < b), "{path:?}: {pixels:?}");
    if !pixels.is_empty() {
        let (row0, row1, col0, col1) = scratch.bounds(path, width, height).expect("the bounds");
        assert!(
            pixels
                .iter()
                .all(|(y, x)| (row0..=row1).contains(y) && (col0..=col1).contains(x)),
            "{path:?}"
        );
    }
    pixels.into_iter().collect()
}

fn painted(path: &Path, rule: FillRule) -> Pixels {
    painted_on(path, rule, SIZE)
}

/// The pixels of `columns` in `rows`.
fn block(rows: std::ops::Range<i64>, columns: std::ops::Range<i64>) -> Pixels {
    rows.flat_map(|y| columns.clone().map(move |x| (y, x)))
        .collect()
}

/// Whether the pixels are one piece by their eight neighbors.
fn connected(pixels: &Pixels) -> bool {
    let mut left = pixels.clone();
    let mut next: Vec<_> = left.pop_first().into_iter().collect();
    while let Some((y, x)) = next.pop() {
        next.extend(
            (y - 1..=y + 1)
                .flat_map(|y| (x - 1..=x + 1).map(move |x| (y, x)))
                .filter(|p| left.remove(p)),
        );
    }
    left.is_empty()
}

#[test]
fn adr0151_i1_rectangles_without_width_or_height() {
    for rule in RULES {
        // On the grid, on the centers and between them.
        for at in [px(5, 1), px(11, 2), px(23, 4)] {
            let (from, to) = (px(2, 1), px(8, 1));
            assert_eq!(painted(&rect(at, from, at, to), rule), block(2..8, 5..6));
            assert_eq!(painted(&rect(from, at, to, at), rule), block(5..6, 2..8));
            assert_eq!(painted(&rect(at, at, at, at), rule), block(5..6, 5..6));
        }
    }
}

#[test]
fn adr0151_i4_two_point_subpaths_are_lines() {
    for closed in [false, true] {
        let line = |a, b| {
            let pixels = painted(&path(&[(&[a, b], closed)]), FillRule::NonZero);
            assert!(connected(&pixels), "{pixels:?}");
            pixels
        };
        let at = px(21, 4);
        assert_eq!(line((at, px(2, 1)), (at, px(9, 1))), block(2..9, 5..6));
        assert_eq!(line((px(2, 1), at), (px(9, 1), at)), block(5..6, 2..9));
        // From (2.1, 2.3) to (30.1, 2.3 + 28 · tan): every column in between.
        for rise in [1, 7, 16, 28, -2] {
            let pixels = line((538, 589), (538 + px(28, 1), 589 + px(rise, 1)));
            let columns: BTreeSet<_> = pixels.iter().map(|p| p.1).collect();
            assert!(columns.is_superset(&(2..30).collect()), "{pixels:?}");
        }
    }
}

#[test]
fn adr0151_i4_a_line_in_short_segments_keeps_its_pixels() {
    let line = |pieces: i32| {
        let points: Vec<_> = (0..=pieces)
            .map(|i| {
                (
                    px(5, 1) + px(30 * i, pieces),
                    px(59, 10) + px(30 * i, pieces),
                )
            })
            .collect();
        painted(
            &stroke(&path(&[(&points, false)]), i64::from(px(33, 200))),
            FillRule::NonZero,
        )
    };
    let whole = line(1);
    assert_eq!(whole.len(), 30);
    assert!(connected(&whole));
    assert_eq!(line(80), whole);
    assert_eq!(line(320), whole);
}

#[test]
fn adr0151_i3_a_rectangle_drawn_twice_cancels() {
    for (x0, y0, x1, y1) in [(700, 700, 2100, 2100), (700, 700, 760, 2100)] {
        let corners = corners(x0, y0, x1, y1);
        let twice = path(&[(&corners, true), (&corners, true)]);
        assert_eq!(painted(&twice, FillRule::EvenOdd), Pixels::new());
        assert_eq!(
            painted(&twice, FillRule::NonZero),
            painted(&rect(x0, y0, x1, y1), FillRule::NonZero)
        );
    }
}

#[test]
fn adr0151_i3_a_hole_that_shares_an_edge() {
    let (near, far) = (px(2, 1), px(10, 1));
    let mut hole = corners(px(6, 1), near, far, far);
    hole.reverse();
    for rule in RULES {
        let path = path(&[(&corners(near, near, far, far), true), (&hole, true)]);
        assert_eq!(painted(&path, rule), block(2..10, 2..6));
    }
}

#[test]
fn adr0151_i1_small_rectangles_paint_one_pixel() {
    let side = px(3, 10);
    let at = |x, y| painted(&rect(x, y, x + side, y + side), FillRule::NonZero);
    for x in [px(5, 1), px(21, 4), px(28, 5), px(39, 7)] {
        for y in [px(9, 1), px(19, 2), px(48, 5)] {
            assert_eq!(at(x, y), block(9..10, 5..6), "{x} {y}");
        }
    }
    // Across the borders of the pixels, every place paints one of them.
    for x in 0..ONE {
        for y in [0, 90, 200, 230] {
            let pixels = at(px(5, 1) + x, px(9, 1) + y);
            assert_eq!(pixels.len(), 1, "{x} {y}");
            assert!(pixels.is_subset(&block(9..11, 5..7)), "{x} {y}");
        }
    }
}

#[test]
fn adr0151_i4_thin_lines_at_every_eighth_of_a_pixel() {
    // 0.05, 0.33, 1 and 1.5 pixels, as halves.
    for (half, most) in [(6, 1), (42, 1), (128, 1), (192, 2)] {
        for eighth in 0..8 {
            let at = px(10, 1) + px(eighth, 8);
            let (from, to) = (px(4, 1), px(34, 1));
            let line = |a, b| {
                let pixels = painted(&stroke(&path(&[(&[a, b], false)]), half), FillRule::NonZero);
                assert!(connected(&pixels), "{half} {eighth}");
                pixels
            };
            let down = line((at, from), (at, to));
            let across: Pixels = line((from, at), (to, at))
                .into_iter()
                .map(|(y, x)| (x, y))
                .collect();
            for pixels in [down, across] {
                for row in 0..40 {
                    let count = pixels.iter().filter(|p| p.0 == row).count();
                    let expected = if (4..34).contains(&row) {
                        1..=most
                    } else {
                        0..=0
                    };
                    assert!(expected.contains(&count), "{half} {eighth} {row}: {count}");
                }
            }
            // Thirty degrees, near enough.
            let slanted = line((at, from), (at + px(26, 1), from + px(15, 1)));
            assert!(slanted.len() >= 26, "{half} {eighth}");
        }
    }
}

#[test]
fn adr0151_i3_an_aligned_line_is_one_pixel_wide() {
    let line = |a, b| painted(&stroke(&path(&[(&[a, b], false)]), 128), FillRule::NonZero);
    let (at, from, to) = (px(21, 2), px(3, 1), px(20, 1));
    assert_eq!(line((at, from), (at, to)), block(3..20, 10..11));
    assert_eq!(line((from, at), (to, at)), block(10..11, 3..20));
}

#[test]
fn adr0151_i2_a_center_on_an_edge() {
    // The lower edges hold the centers on them, the upper ones do not.
    let (low, high) = (px(5, 2), px(13, 2));
    for rule in RULES {
        assert_eq!(
            painted(&rect(low, low, high, high), rule),
            block(2..6, 2..6)
        );
        let inner = rect(low + 1, low + 1, high + 1, high + 1);
        assert_eq!(painted(&inner, rule), block(3..7, 3..7));
    }
}

#[test]
fn adr0151_i2_rectangles_that_share_an_edge() {
    for edge in [px(8, 1), px(17, 2), px(35, 4)] {
        let (left, right) = (
            corners(px(3, 1), px(3, 1), edge, px(12, 1)),
            corners(edge, px(3, 1), px(14, 1), px(12, 1)),
        );
        for rule in RULES {
            let whole = block(3..12, 3..14);
            assert_eq!(
                painted(&path(&[(&left, true), (&right, true)]), rule),
                whole
            );
            let (left, right) = (
                painted(&path(&[(&left, true)]), rule),
                painted(&path(&[(&right, true)]), rule),
            );
            assert!(left.is_disjoint(&right), "{edge}");
            assert_eq!(&left | &right, whole, "{edge}");
        }
    }
}

#[test]
fn adr0151_i2_a_hole_that_holds_no_center() {
    let outer = corners(px(2, 1), px(2, 1), px(12, 1), px(12, 1));
    // Between the center lines, across one, and along a column of centers.
    for (x0, y0, x1, y1) in [
        (px(23, 4), px(23, 4), px(25, 4), px(25, 4)),
        (px(23, 4), px(21, 4), px(25, 4), px(25, 4)),
        (px(23, 4), px(3, 1), px(25, 4), px(11, 1)),
    ] {
        let mut hole = corners(x0, y0, x1, y1);
        hole.reverse();
        for rule in RULES {
            let path = path(&[(&outer, true), (&hole, true)]);
            assert_eq!(painted(&path, rule), block(2..12, 2..12));
        }
    }
}

#[test]
fn adr0151_i2_the_rules_differ_where_subpaths_overlap() {
    let path = path(&[
        (&corners(px(2, 1), px(2, 1), px(9, 1), px(9, 1)), true),
        (&corners(px(5, 1), px(5, 1), px(12, 1), px(12, 1)), true),
    ]);
    let (union, both) = (&block(2..9, 2..9) | &block(5..12, 5..12), block(5..9, 5..9));
    assert_eq!(painted(&path, FillRule::NonZero), union);
    assert_eq!(painted(&path, FillRule::EvenOdd), &union - &both);
}

#[test]
fn adr0151_i1_lines_partly_off_the_plate() {
    let (near, far) = (px(-5, 1), px(50, 1));
    let thin = |at| (at, at + 12);
    for at in [px(7, 1) + 20, px(15, 2) - 6, px(8, 1) - 13] {
        let (a, b) = thin(at);
        let fill = |x0, y0, x1, y1| painted(&rect(x0, y0, x1, y1), FillRule::NonZero);
        assert_eq!(fill(a, near, b, far), block(0..40, 7..8));
        assert_eq!(fill(near, a, far, b), block(7..8, 0..40));
        assert_eq!(fill(a, px(30, 1), b, far), block(30..40, 7..8));
        assert_eq!(fill(near, a, px(3, 1), b), block(7..8, 0..3));
    }
    // An interval is cut before its middle is taken.
    let wide = rect(near, px(3, 1), px(1, 4), px(5, 1));
    assert_eq!(painted(&wide, FillRule::NonZero), block(3..5, 0..1));
    // Wholly off the plate, on each side.
    for (a, b) in [(px(-2, 1), px(-1, 1)), (px(40, 1), px(41, 1))] {
        assert_eq!(
            painted(&rect(a, near, b, far), FillRule::NonZero),
            Pixels::new()
        );
        assert_eq!(
            painted(&rect(near, a, far, b), FillRule::NonZero),
            Pixels::new()
        );
        let dot = rect(a, a, a + 20, a + 20);
        assert_eq!(painted(&dot, FillRule::NonZero), Pixels::new());
    }
}

#[test]
fn adr0151_i1_a_clip_of_no_area_keeps_a_line_or_a_point() {
    let clip = |path: &Path| {
        let mut clip = Clip::default();
        let mut scratch = Scratch::scanning(Scan::Centers);
        clip.intersect_into(None, path, FillRule::NonZero, 40, 40, &mut scratch);
        clip
    };
    let (at, from, to) = (px(21, 4), px(3, 1), px(9, 1));
    for (path, bounds) in [
        (rect(at, from, at, to), (5, 3, 6, 9)),
        (rect(from, at, to, at), (3, 5, 9, 6)),
        (rect(at, at, at, at), (5, 5, 6, 6)),
        (path(&[(&[(at, at)], true)]), (5, 5, 6, 6)),
    ] {
        let clip = clip(&path);
        assert_eq!(clip.bounds(), Some(bounds));
        let (x0, y0, x1, y1) = bounds;
        assert!((y0..y1).all(|y| (x0..x1).all(|x| clip.value(x, y) == 255)));
    }
    assert!(clip(&path(&[(&[(at, at)], false)])).is_empty());
    assert!(clip(&Path::new()).is_empty());
}

#[test]
fn adr0151_i1_subpaths_of_one_point() {
    for (x, y) in [(px(5, 1), px(7, 1)), (px(11, 2), px(15, 2)), (1500, 2000)] {
        let point: &[Point] = &[(x, y)];
        for rule in RULES {
            assert_eq!(painted(&path(&[(point, false)]), rule), Pixels::new());
            assert_eq!(painted(&path(&[(point, true)]), rule), block(7..8, 5..6));
        }
    }
}

#[test]
fn adr0151_the_work_follows_the_outline() {
    let mut scratch = Scratch::scanning(Scan::Centers);
    let mut scan = |path: &Path, size: (usize, usize)| {
        let mut pixels = 0;
        visit_rows(
            path,
            FillRule::NonZero,
            size.0,
            size.1,
            &mut scratch,
            |_, _, alphas| {
                pixels += alphas.len();
            },
        );
        let buffers = &scratch.centers;
        let crossings = buffers.rows.len() + buffers.columns.len();
        (pixels, crossings, buffers.runs.len())
    };
    // A small shape on the largest plate, and one that fills its plate.
    let small = rect(px(3, 1), px(3, 1), px(8, 1), px(6, 1));
    assert_eq!(scan(&small, (1 << 23, 1 << 23)), (15, 16, 3));
    let large = rect(px(-9, 1), px(-9, 1), px(5000, 1), px(5000, 1));
    assert_eq!(scan(&large, (3000, 2000)), (6_000_000, 10_000, 2000));
}

/// A value of `0..n`, by xorshift.
fn random(seed: &mut u64, n: i32) -> i32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 33) as i32 % n
}

/// `n / d`, with `d` above 0.
#[derive(Clone, Copy, Debug)]
struct Ratio(i128, i128);

impl Ratio {
    fn floor(self) -> i64 {
        self.0.div_euclid(self.1) as i64
    }
}

impl PartialEq for Ratio {
    fn eq(&self, other: &Ratio) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Ratio {}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Ratio) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ratio {
    fn cmp(&self, other: &Ratio) -> Ordering {
        (self.0 * other.1).cmp(&(other.0 * self.1))
    }
}

/// Where the closed polygon crosses the line `2 v = 2 line + 1` in pixels,
/// along the other axis, with the directions.
fn hits(points: &[Point], line: i64, by_column: bool) -> Vec<(Ratio, i32)> {
    let one = i128::from(ONE);
    let flip = |(x, y): Point| {
        let (x, y) = (i128::from(x), i128::from(y));
        if by_column { (y, x) } else { (x, y) }
    };
    let center = i128::from(line) * one + one / 2;
    (0..points.len())
        .filter_map(|i| {
            let (a, b) = (flip(points[i]), flip(points[(i + 1) % points.len()]));
            let ((lo, hi), sign) = if a.1 < b.1 { ((a, b), 1) } else { ((b, a), -1) };
            let rise = hi.1 - lo.1;
            (lo.1 <= center && center < hi.1).then(|| {
                let along = lo.0 * rise + (hi.0 - lo.0) * (center - lo.1);
                (Ratio(along, rise * one), sign)
            })
        })
        .collect()
}

/// The intervals of positive length inside, in pixels.
fn inside(hits: &[(Ratio, i32)], rule: FillRule) -> Vec<(Ratio, Ratio)> {
    let places: BTreeSet<Ratio> = hits.iter().map(|h| h.0).collect();
    let places: Vec<Ratio> = places.into_iter().collect();
    let mut out: Vec<(Ratio, Ratio)> = Vec::new();
    for pair in places.windows(2) {
        let winding: i32 = hits.iter().filter(|h| h.0 <= pair[0]).map(|h| h.1).sum();
        let holds = match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        };
        match out.last_mut() {
            Some(last) if holds && last.1 == pair[0] => last.1 = pair[1],
            _ if holds => out.push((pair[0], pair[1])),
            _ => {}
        }
    }
    out
}

/// The pixels of the rules of docs/adr/0151, one line after another.
fn reference(path: &Path, rule: FillRule, (width, height): (usize, usize)) -> Pixels {
    let (width, height) = (width as i64, height as i64);
    let subpaths: Vec<_> = path
        .subpaths()
        .filter(|s| s.points.len() > 1 || s.closed)
        .collect();
    let axes = [(false, height, width), (true, width, height)];
    let place = |by_column, line, at| if by_column { (at, line) } else { (line, at) };
    let mut out = Pixels::new();
    for (by_column, lines, length) in axes {
        for line in 0..lines {
            let hits: Vec<_> = subpaths
                .iter()
                .flat_map(|s| hits(s.points, line, by_column))
                .collect();
            for (a, b) in inside(&hits, rule) {
                let (a, b) = (a.max(Ratio(0, 1)), b.min(Ratio(length.into(), 1)));
                if a >= b {
                    continue;
                }
                let centers: Vec<_> = (0..length)
                    .filter(|&k| {
                        let center = Ratio(2 * i128::from(k) + 1, 2);
                        a <= center && center < b
                    })
                    .collect();
                if centers.is_empty() {
                    let middle = Ratio(a.0 * b.1 + b.0 * a.1, 2 * a.1 * b.1);
                    out.insert(place(by_column, line, middle.floor()));
                } else if !by_column {
                    out.extend(centers.into_iter().map(|k| (line, k)));
                }
            }
        }
    }
    let mut points = Pixels::new();
    for s in &subpaths {
        let lines: Vec<_> = axes
            .iter()
            .flat_map(|&(by_column, lines, _)| (0..lines).map(move |line| (by_column, line)))
            .map(|(by_column, line)| (by_column, line, hits(s.points, line, by_column)))
            .filter(|(_, _, hits)| !hits.is_empty())
            .collect();
        if lines.is_empty() {
            let middle = |v: fn(&Point) -> i32| {
                let of = |v: Option<i32>| i64::from(v.expect("a point"));
                let (lo, hi) = (s.points.iter().map(v).min(), s.points.iter().map(v).max());
                (of(lo) + of(hi)).div_euclid(2 * i64::from(ONE))
            };
            points.insert((middle(|p| p.1), middle(|p| p.0)));
        } else if lines
            .iter()
            .all(|(_, _, hits)| inside(hits, rule).is_empty())
        {
            for (by_column, line, hits) in &lines {
                out.extend(hits.iter().map(|h| place(*by_column, *line, h.0.floor())));
            }
        }
    }
    let on_plate = |p: &(i64, i64)| (0..height).contains(&p.0) && (0..width).contains(&p.1);
    out.retain(on_plate);
    points
        .retain(|&(y, x)| on_plate(&(y, x)) && block(y - 1..y + 2, x - 1..x + 2).is_disjoint(&out));
    &out | &points
}

#[test]
fn adr0151_i2_i3_random_polygons_match_the_reference() {
    const PLATE: (usize, usize) = (10, 8);
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    let mut thin = 0;
    for case in 0..20_000 {
        // Coordinates on the grid, on the centers, or anywhere; near a
        // pixel, around the plate, or as far as they go.
        let step = [256, 128, 64, 1][random(&mut seed, 4) as usize];
        let reach = [300, 2000, 5000, i32::MAX / 2][random(&mut seed, 20).min(15) as usize / 5];
        let origin = (random(&mut seed, 3200) - 320, random(&mut seed, 2700) - 320);
        let mut path = Path::new();
        for _ in 0..=random(&mut seed, 3) {
            let mut points: Vec<Point> = (0..=random(&mut seed, 6))
                .map(|_| {
                    let mut at = |from: i32| {
                        let v = i64::from(random(&mut seed, reach)) * 2 - i64::from(reach);
                        let v = (i64::from(from) + v) / i64::from(step) * i64::from(step);
                        v.clamp(i32::MIN.into(), i32::MAX.into()) as i32
                    };
                    (at(origin.0), at(origin.1))
                })
                .collect();
            if random(&mut seed, 3) == 0 {
                // There and back: no area.
                points.extend(points.clone().into_iter().rev());
            }
            add(&mut path, &points, random(&mut seed, 2) == 0);
            if random(&mut seed, 6) == 0 {
                add(&mut path, &points, true);
            }
        }
        for rule in RULES {
            let expected = reference(&path, rule, PLATE);
            assert_eq!(
                painted_on(&path, rule, PLATE),
                expected,
                "{case} {rule:?} {path:?}"
            );
            thin += usize::from((1..6).contains(&expected.len()));
        }
    }
    assert!(thin > 2_000, "{thin}");
}

#[test]
fn adr0151_i1_a_random_subpath_on_the_plate_paints() {
    let mut seed = 0x2545_f491_4f6c_dd1d;
    for _ in 0..5_000 {
        let (x, y) = (random(&mut seed, 7000), random(&mut seed, 7000));
        let reach = [20, 200, 3000][random(&mut seed, 3) as usize];
        let points: Vec<Point> = (0..2 + random(&mut seed, 4))
            .map(|_| (x + random(&mut seed, reach), y + random(&mut seed, reach)))
            .collect();
        let path = path(&[(&points, true)]);
        for rule in RULES {
            assert!(!painted(&path, rule).is_empty(), "{path:?}");
        }
    }
}

#[test]
fn adr0151_i4_random_lines_are_connected() {
    let mut seed = 0x0123_4567_89ab_cdef;
    for _ in 0..5_000 {
        let mut at = || px(1, 1) + random(&mut seed, px(38, 1));
        let (a, b) = ((at(), at()), (at(), at()));
        let half = i64::from(1 + random(&mut seed, 250));
        let pixels = painted(&stroke(&path(&[(&[a, b], false)]), half), FillRule::NonZero);
        assert!(connected(&pixels), "{a:?} {b:?} {half}: {pixels:?}");
    }
}
