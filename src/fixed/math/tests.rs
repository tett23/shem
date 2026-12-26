//! The fixed-point functions against values computed to 80 decimal digits
//! by `bc -l` (docs/adr/0065).

use super::*;

/// The quotients of the series against the division of `i128`.
#[test]
fn adr0143_i1_a_quotient_of_a_term_is_that_of_i128() {
    let mut state = 11u64;
    for n in 1..=200i128 {
        for t in [-(1i128 << 62), -1, 0, 1, 1i128 << 62] {
            assert_eq!(quotient(t, n), t / n, "{t} / {n}");
        }
        for shift in 0..63 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let t = i128::from(state >> 2) >> shift;
            for t in [t, -t, ONE >> shift, (ONE >> shift) - 1] {
                assert_eq!(quotient(t, n), t / n, "{t} / {n}");
            }
        }
    }
}

/// `(function, x, y, round(f(x, y) × 2^32))` with `x` and `y` in units of
/// 2^-32.
const TABLE: &[(&str, i64, i64, i64)] = &[
    ("exp", -85899345920, 0, 9),
    ("exp", -23622320128, 0, 17552550),
    ("exp", -4294967296, 0, 1580030169),
    ("exp", -528280977, 0, 3797883512),
    ("exp", 0, 0, 4294967296),
    ("exp", 1, 0, 4294967297),
    ("exp", 1234567891, 0, 5725266953),
    ("exp", 2147483648, 0, 7081203938),
    ("exp", 4294967296, 0, 11674931555),
    ("exp", 9889527711, 0, 42949673363),
    ("exp", 42949672960, 0, 94602950235157),
    ("exp", 90194313216, 0, 5664270449055626585),
    ("ln", 1, 0, -95265423098),
    ("ln", 4295, 0, -59337133320),
    ("ln", 1234567891, 0, -5354634160),
    ("ln", 2147483648, 0, -2977044472),
    ("ln", 4294967295, 0, -1),
    ("ln", 4294967296, 0, 0),
    ("ln", 4294967297, 0, 1),
    ("ln", 11674931555, 0, 4294967296),
    ("ln", 42949672960, 0, 9889527671),
    ("ln", 1099511627776, 0, 23816355775),
    ("ln", 9223372036854775807, 0, 92288378626),
    ("log", 1, 0, -41373247568),
    ("log", 429497, 0, -17179868010),
    ("log", 2147483648, 0, -1292913986),
    ("log", 4294967296, 0, 0),
    ("log", 42949672960, 0, 4294967296),
    ("log", 429496729600, 0, 8589934592),
    ("log", 98765432101, 0, 5848221203),
    ("log", 4294967296000, 0, 12884901888),
    ("pow", 2147483648, 1789569707, 3217589947),
    ("pow", 1234567891, 1789569707, 2554805405),
    ("pow", 4294967296, 7300946837, 4294967296),
    ("pow", 8589934592, 42949672960, 4398046511104),
    ("pow", 12884901888, 8589934592, 38654705664),
    ("pow", -8589934592, 12884901888, -34359738368),
    ("pow", -8589934592, 8589934592, 17179869184),
    ("pow", 2147483648, -8589934592, 17179869184),
    ("pow", 429496730, 10307921510, 17098573),
    ("pow", 3006477107, 9663676416, 1924998747),
    ("pow", 42949672960, -2147483648, 1358187913),
    ("pow", 8589934592, 128849018880, 4611686018427387904),
    ("sin", 0, 0, 0),
    ("cos", 0, 0, 4294967296),
    ("sin", 128849018880, 0, 2147483648),
    ("cos", 128849018880, 0, 3719550787),
    ("sin", 193273528320, 0, 3037000500),
    ("cos", 193273528320, 0, 3037000500),
    ("sin", 386547056640, 0, 4294967296),
    ("cos", 386547056640, 0, 0),
    ("sin", 1, 0, 0),
    ("cos", 1, 0, 4294967296),
    ("sin", 1234567891, 0, 21547184),
    ("cos", 1234567891, 0, 4294913246),
    ("sin", -1234567891, 0, -21547184),
    ("cos", -1234567891, 0, 4294913246),
    ("sin", 773094113280, 0, 0),
    ("cos", 773094113280, 0, -4294967296),
    ("sin", 1546188226560, 0, 0),
    ("cos", 1546188226560, 0, 4294967296),
    ("sin", -987654321012, 0, 3288023980),
    ("cos", -987654321012, 0, -2763266614),
    ("sin", 5153960755200, 0, 3719550787),
    ("cos", 5153960755200, 0, -2147483648),
    ("atan", 0, 4294967296, 0),
    ("atan", 4294967296, 0, 386547056640),
    ("atan", 4294967296, 4294967296, 193273528320),
    ("atan", -4294967296, 4294967296, 1352914698240),
    ("atan", 4294967296, -4294967296, 579820584960),
    ("atan", -4294967296, -4294967296, 966367641600),
    ("atan", 0, -4294967296, 773094113280),
    ("atan", -4294967296, 0, 1159641169920),
    ("atan", 1234567891, 9876543210, 30601711951),
    ("atan", 9876543210, -1234567891, 417148768591),
    ("atan", 7438883933, 4294967296, 257694920221),
    ("atan", -1, 4294967296, 1546188226503),
    ("sqrt", 0, 0, 0),
    ("sqrt", 1, 0, 65536),
    ("sqrt", 2, 0, 92682),
    ("sqrt", 4294967296, 0, 4294967296),
    ("sqrt", 8589934592, 0, 6074001000),
    ("sqrt", 1234567891, 0, 2302700310),
    ("sqrt", 42949672960, 0, 13581879131),
    ("sqrt", 9223372036854775807, 0, 199032864766430),
];

fn evaluate(name: &str, x: i64, y: i64) -> Result<Fixed> {
    let (x, y) = (Fixed::from_raw(x), Fixed::from_raw(y));
    match name {
        "exp" => exp(x),
        "ln" => ln(x),
        "log" => log10(x),
        "pow" => pow(x, y),
        "sin" => sin_degrees(x),
        "cos" => cos_degrees(x),
        "atan" => atan_degrees(x, y),
        "sqrt" => sqrt(x),
        _ => unreachable!(),
    }
}

/// The bound of the error in units of 2^-32: one unit, and for the large
/// results of `exp` and `pow`, also 2^-52 of the result.
fn bound(expected: i64) -> i64 {
    1 + (expected.unsigned_abs() >> 52) as i64
}

#[test]
fn adr0065_i6_the_functions_are_within_their_bound_of_the_table() {
    for &(name, x, y, expected) in TABLE {
        let got = evaluate(name, x, y).unwrap().raw();
        assert!(
            (got - expected).abs() <= bound(expected),
            "{name}({x}, {y}) = {got}, expected {expected}"
        );
    }
}

#[test]
fn adr0065_i6_most_values_of_the_table_are_the_nearest() {
    let exact = TABLE
        .iter()
        .filter(|&&(name, x, y, expected)| evaluate(name, x, y).unwrap().raw() == expected)
        .count();
    assert!(exact * 10 >= TABLE.len() * 9, "{exact} of {}", TABLE.len());
}

#[test]
fn adr0065_i6_exact_values_are_exact() {
    let n = |v: i64| Fixed::from_int(v).unwrap();
    let half = Fixed::from_raw(1 << 31);
    assert_eq!(pow(n(3), n(2)).unwrap(), n(9));
    assert_eq!(pow(n(-2), n(3)).unwrap(), n(-8));
    assert_eq!(pow(n(2), n(-1)).unwrap(), half);
    assert_eq!(pow(n(0), n(2)).unwrap(), n(0));
    assert_eq!(pow(n(5), n(0)).unwrap(), n(1));
    assert_eq!(sin_degrees(n(30)).unwrap(), half);
    assert_eq!(sin_degrees(n(90)).unwrap(), n(1));
    assert_eq!(sin_degrees(n(180)).unwrap(), n(0));
    assert_eq!(cos_degrees(n(0)).unwrap(), n(1));
    assert_eq!(cos_degrees(n(60)).unwrap(), half);
    assert_eq!(cos_degrees(n(-180)).unwrap(), n(-1));
    assert_eq!(atan_degrees(n(1), n(0)).unwrap(), n(90));
    assert_eq!(atan_degrees(n(0), n(-1)).unwrap(), n(180));
    assert_eq!(atan_degrees(n(-1), n(-1)).unwrap(), n(225));
    assert_eq!(ln(n(1)).unwrap(), n(0));
    assert_eq!(log10(n(1000)).unwrap(), n(3));
    assert_eq!(exp(n(0)).unwrap(), n(1));
    assert_eq!(sqrt(n(9)).unwrap(), n(3));
}

#[test]
fn adr0065_i6_points_without_a_value_are_errors() {
    let n = |v: i64| Fixed::from_int(v).unwrap();
    let half = Fixed::from_raw(1 << 31);
    assert!(ln(n(0)).is_err());
    assert!(ln(n(-1)).is_err());
    assert!(log10(n(0)).is_err());
    assert!(sqrt(n(-1)).is_err());
    assert!(pow(n(0), n(-1)).is_err());
    assert!(pow(n(-2), half).is_err());
    assert!(atan_degrees(n(0), n(0)).is_err());
    // e^22 and 2^31 do not fit in Q32.32; e^-30 rounds to 0.
    assert!(exp(n(22)).is_err());
    assert!(pow(n(2), n(31)).is_err());
    assert_eq!(exp(n(-30)).unwrap(), n(0));
}
