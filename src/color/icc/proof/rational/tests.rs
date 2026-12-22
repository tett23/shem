//! The search of the rounding against the one of before docs/adr/0141.

use super::*;

type Below<'a> = &'a mut dyn FnMut(u64) -> Result<bool>;
type Search = fn(Option<u64>, u64, Below) -> Result<u64>;

/// The bisection of the whole range, without an estimate.
fn full_bisection(_: Option<u64>, limit: u64, below: Below) -> Result<u64> {
    let (mut low, mut high) = (0, limit + 1);
    while low < high {
        let mid = low + (high - low) / 2;
        if below(mid)? {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    (low <= limit).then_some(low).ok_or_else(Error::overflow)
}

/// The search of before docs/adr/0141.
fn search_before(guess: Option<u64>, limit: u64, below: Below) -> Result<u64> {
    if let Some(guess) = guess.filter(|&guess| guess <= limit)
        && below(guess)?
        && (guess == 0 || !below(guess - 1)?)
    {
        return Ok(guess);
    }
    full_bisection(None, limit, below)
}

fn search_now(guess: Option<u64>, limit: u64, below: Below) -> Result<u64> {
    least_below(guess, limit, below)
}

/// `pow` of before docs/adr/0141, with the search as an argument.
fn pow_with(search: Search, base: Fixed, p: i64, q: u64) -> Result<Fixed> {
    if q == 0 {
        return Err(Error::new("an ICC power has a zero exponent denominator"));
    }
    if p == 0 {
        return Ok(Fixed::ONE);
    }
    if base == Fixed::ZERO {
        return if p > 0 {
            Ok(Fixed::ZERO)
        } else {
            Err(Error::new("zero to a negative ICC power"))
        };
    }
    let common = gcd(p.unsigned_abs(), q);
    let numerator = (i128::from(p) / i128::from(common)) as i64;
    let denominator = q / common;
    let negative = base < Fixed::ZERO;
    if negative && denominator.is_multiple_of(2) {
        return Err(Error::new("a non-real ICC power"));
    }
    if numerator == 1 && denominator == 1 {
        return Ok(base);
    }
    let negative_result = negative && numerator % 2 != 0;
    let magnitude = u128::from(base.raw().unsigned_abs());
    let powered = interval_power(
        Interval::exact(Binary::dyadic(magnitude, 32)),
        numerator.unsigned_abs(),
    );
    let comparison = Power {
        base: magnitude,
        numerator,
        denominator,
        powered,
    };
    let limit = i64::MAX as u64 + u64::from(negative_result);
    let guess = Fixed::from_wide(comparison.base as i128)
        .and_then(|base| {
            let exponent = div_round(
                i128::from(comparison.numerator) << 32,
                i128::from(comparison.denominator),
            );
            math::pow(base, Fixed::from_wide(exponent)?)
        })
        .ok()
        .map(|guess| guess.raw() as u64);
    let rounded = search(guess, limit, &mut |raw| comparison.below_midpoint(raw))?;
    let value = i128::from(rounded);
    Fixed::from_wide(if negative_result { -value } else { value })
}

#[test]
fn adr0141_i2_powers_match_the_full_bisection() {
    let one = Fixed::ONE.raw();
    let threshold = (216 * i128::from(one) / 24389) as i64;
    let mut bases = vec![i64::MAX - 1, i64::MAX, i64::MIN, i64::MIN + 1, 1 << 54];
    for center in [0, one, threshold] {
        bases.extend(center - 20..=center + 20);
    }
    // x^(3/2) is exactly between two values of Q32.32 for these.
    bases.extend((1..200).step_by(2).map(|root: i64| (root * root) << 10));
    let mut state = 0x0141_0002u64;
    let mut next = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    bases.extend((0..300).map(|_| (next() >> 32) as i64));
    bases.extend((0..300).map(|_| (next() >> (1 + next() % 62)) as i64));
    bases.extend((0..50).map(|_| -((next() >> (1 + next() % 62)) as i64)));

    let (mut values, mut errors) = (0, 0);
    for (p, q) in [(1, 3), (12, 5), (78643, 32768), (3, 2)] {
        for p in [p, -p] {
            for &raw in &bases {
                let base = Fixed::from_raw(raw);
                let actual = pow(base, p, q);
                for search in [full_bisection as Search, search_before] {
                    assert_eq!(actual, pow_with(search, base, p, q), "{raw} ^ ({p}/{q})");
                }
                if actual.is_ok() {
                    values += 1;
                } else {
                    errors += 1;
                }
            }
        }
    }
    assert!(values > 3000 && errors > 300, "{values} {errors}");
}

/// Bounds that cannot be told apart from the midpoint above `undecided`.
fn undecidable(answer: u64, undecided: u64) -> impl FnMut(u64) -> Result<bool> {
    move |n| {
        if n == undecided {
            Err(Error::new(
                "cannot resolve an ICC power at the rounding boundary",
            ))
        } else {
            Ok(n >= answer)
        }
    }
}

#[test]
fn adr0141_i2_an_undecided_midpoint_fails_as_before() {
    // The estimate is one too high, and its second lower neighbor undecided.
    let (guess, answer) = (1000, 999);
    let limit = i64::MAX as u64;
    let error = least_below(Some(guess), limit, undecidable(answer, guess - 2)).unwrap_err();
    for search in [full_bisection as Search, search_before] {
        let before = search(Some(guess), limit, &mut undecidable(answer, guess - 2));
        assert_eq!(Err(error.clone()), before);
    }
    // The answer is the undecided value or the next one.
    for answer in 0..=11u64 {
        for undecided in [Some(answer), answer.checked_sub(1)].into_iter().flatten() {
            for guess in (0..=12).map(Some).chain([None]) {
                let [now, before, bisected] = [search_now as Search, search_before, full_bisection]
                    .map(|search| search(guess, 10, &mut undecidable(answer, undecided)));
                assert_eq!(now, before, "{guess:?} {answer} {undecided}");
                assert_eq!(now, bisected, "{guess:?} {answer} {undecided}");
            }
        }
    }
}

#[test]
fn adr0141_i2_estimates_at_the_limits_match_the_full_bisection() {
    // An answer past the limit is an overflow.
    for limit in [0, 1, 2, 10, i64::MAX as u64, i64::MAX as u64 + 1] {
        let near = |center: u64| center.saturating_sub(4)..=center + 4;
        let values: Vec<u64> = near(0).chain(near(limit)).chain(near(limit / 2)).collect();
        for &answer in values.iter().filter(|&&answer| answer <= limit + 1) {
            for guess in values.iter().copied().map(Some).chain([None]) {
                let [now, before, bisected] = [search_now as Search, search_before, full_bisection]
                    .map(|search| search(guess, limit, &mut |n| Ok(n >= answer)));
                assert_eq!(now, before, "{guess:?} {answer} {limit}");
                assert_eq!(now, bisected, "{guess:?} {answer} {limit}");
                assert_eq!(now.is_ok(), answer <= limit);
            }
        }
    }
}

#[test]
fn adr0141_i5_an_estimate_one_too_high_takes_three_comparisons() {
    let limit = i64::MAX as u64;
    for (guess, answer, expected) in [
        (0, 0, 1),
        (1, 0, 2),
        (1, 1, 2),
        (2, 1, 3),
        (1000, 1000, 2),
        (1000, 999, 3),
        (limit, limit, 2),
        (limit, limit - 1, 3),
    ] {
        let mut comparisons = 0;
        let found = least_below(Some(guess), limit, |n| {
            comparisons += 1;
            Ok(n >= answer)
        });
        assert_eq!(found, Ok(answer));
        assert_eq!(comparisons, expected, "{guess} for {answer}");
    }
}
