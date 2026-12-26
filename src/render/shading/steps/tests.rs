use super::super::{Geometry, corners};
use super::*;
use crate::fixed::{Fixed, Matrix};

fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 20
}

/// A number of either sign below `2^bits` in Q32, often a short one, whose
/// quotients fall halfway between two values.
fn number(state: &mut u64, bits: u32) -> i64 {
    let v = (next(state) & ((1 << (bits + 32).min(43)) - 1)) as i64;
    let v = if next(state) & 1 == 0 {
        v
    } else {
        v >> 28 << 28
    };
    if next(state) & 1 == 0 { v } else { -v }
}

#[test]
fn adr0143_i5_the_steps_give_the_positions_of_the_divisions() {
    let mut state = 33;
    let mut stepped = 0;
    let size = (37, 5);
    for trial in 0..4000 {
        let v = [6, 6, 6, 6, 10, 10].map(|bits| Fixed::from_raw(number(&mut state, bits)));
        // Half of the matrices keep the axes, as most pages do.
        let v = if trial % 2 == 0 {
            [v[0], Fixed::ZERO, Fixed::ZERO, v[3], v[4], v[5]]
        } else {
            v
        };
        let Some(inverse) = Inverse::new(Matrix::new(v)).unwrap() else {
            continue;
        };
        let Ok(corners) = corners(&inverse, size) else {
            continue;
        };
        let origin = (number(&mut state, 8), number(&mut state, 8));
        let (dx, dy) = (number(&mut state, 9), number(&mut state, 9));
        let delta = if trial % 3 == 0 { (0, dy) } else { (dx, dy) };
        let geometry = Geometry::Axial {
            origin,
            delta,
            length_squared: square(delta.0) + square(delta.1),
        };
        if delta == (0, 0) || geometry.prepare(&corners).is_err() {
            continue;
        }
        let points = Points::new(&inverse);
        let mut axis = Axis::new(&points, &corners, origin, delta);
        stepped += usize::from(axis.is_some());
        for y in 0..size.1 {
            let first = (y * 7) % 11;
            let mut row = points.row(first, y).unwrap();
            axis.iter_mut().for_each(Axis::restart);
            for x in first..size.0 {
                let point = row.next().unwrap();
                assert_eq!(point, inverse.center(x, y).unwrap(), "{v:?} at {x}, {y}");
                let Some(axis) = &mut axis else { continue };
                let place = geometry.place(point, [true; 2], 0).unwrap().unwrap();
                assert_eq!(
                    axis.place(point).unwrap(),
                    place,
                    "{v:?} {origin:?} {delta:?} at {x}, {y}"
                );
            }
        }
    }
    assert!(stepped > 2000, "{stepped}");
}

#[test]
fn adr0143_i5_a_quotient_rounds_to_even_for_both_signs() {
    // n × 2^32 / 2^33 is n / 2.
    for (n, expected) in [
        (1, 0),
        (3, 2),
        (5, 2),
        (-1, 0),
        (-3, -2),
        (-5, -2),
        (4, 2),
        (-4, -2),
    ] {
        let q = Quotient::of(n, 1 << 33).unwrap();
        assert_eq!(q.rounded(1 << 33), expected, "{n}");
    }
}

#[test]
fn adr0143_i5_i6_a_projection_that_may_not_fit_is_not_stepped() {
    let inverse = Inverse::new(Matrix::IDENTITY).unwrap().unwrap();
    let corners = corners(&inverse, (9, 9)).unwrap();
    let points = Points::new(&inverse);
    let far = (i64::MIN / 2, i64::MIN / 2);
    assert!(Axis::new(&points, &corners, far, (i64::MAX, i64::MAX)).is_none());
}

#[test]
fn adr0143_i5_a_one_pixel_row_uses_its_exact_center() {
    let matrix = Matrix::new(
        ["19", "7", "-6", "21", "60", "3"].map(|v| Fixed::parse(v.as_bytes()).unwrap()),
    );
    let inverse = Inverse::new(matrix).unwrap().unwrap();
    let points = Points::new(&inverse);
    assert_eq!(points.row(0, 0).unwrap().next(), inverse.center(0, 0));
}
