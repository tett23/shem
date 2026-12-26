use super::*;

/// A deterministic sequence of numbers.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 20
}

#[test]
fn adr0143_i2_a_power_is_within_the_bounds_of_its_range() {
    let mut state = 7;
    for exponent in ["0", ".45454545", "1", "2.4", "2.19921875", "17.5", "64"] {
        let exponent = Fixed::parse(exponent.as_bytes()).unwrap();
        for trial in 0..200 {
            // Ranges of every size, down to neighbours of 2^-32.
            let lo = (next(&mut state) % (1 << 32)) as i64 >> (trial % 28);
            let width = (next(&mut state) % (1 << 32)) as i64 >> (trial % 32);
            let hi = (lo + width).min(1 << 32);
            let range = Bounds::new(Fixed::from_raw(lo), Fixed::from_raw(hi));
            let bounds = range.pow(exponent).unwrap();
            for _ in 0..20 {
                let x = Fixed::from_raw(lo + next(&mut state) as i64 % (hi - lo + 1));
                let y = math::pow(x, exponent).unwrap();
                assert!(bounds.lo <= y && y <= bounds.hi, "{x:?}^{exponent:?}");
            }
        }
    }
}

#[test]
fn adr0143_i2_a_power_beyond_the_proof_has_no_bounds() {
    let two = Fixed::from_int(2).unwrap();
    assert_eq!(Bounds::UNIT.pow(Fixed::from_int(-1).unwrap()), None);
    assert_eq!(Bounds::UNIT.pow(Fixed::from_int(65).unwrap()), None);
    assert_eq!(Bounds::new(Fixed::ZERO, two).pow(two), None);
    let negative = Bounds::new(Fixed::from_raw(-1), Fixed::ONE);
    assert_eq!(negative.pow(two), None);
}

#[test]
fn an_error_at_an_end_leaves_no_bounds() {
    let large = Bounds::point(Fixed::from_raw(i64::MAX));
    assert_eq!(large.plus(large), None);
    assert_eq!(large.widen(1), None);
    assert_eq!(large.map(|v| v.checked_mul(v)), None);
    assert_eq!(
        Bounds::UNIT.minus(Bounds::UNIT),
        Some(Bounds::new(Fixed::from_int(-1).unwrap(), Fixed::ONE))
    );
}

#[test]
fn adr0143_i2_the_power_limit_includes_exactly_sixty_four() {
    let base = Fixed::from_raw(1 << 31);
    let exponent = Fixed::from_int(64).unwrap();
    let range = Bounds::point(base);
    let value = math::pow(base, exponent).unwrap();
    let bounds = range.pow(exponent).unwrap();
    assert!(bounds.lo <= value && value <= bounds.hi);
    assert_eq!(range.pow(Fixed::from_raw(exponent.raw() + 1)), None);
}
