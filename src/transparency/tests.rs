//! The arithmetic of transparency against tables and rational formulas
//! (docs/adr/0073).

use super::{self as t, BlendMode};
use crate::fixed::{Fixed, isqrt};

/// A deterministic sequence of numbers for the tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

#[test]
fn adr0073_i6_the_values_of_the_compositing_functions() {
    let half = t::from_fixed(Fixed::parse(b"0.5").unwrap());
    assert_eq!(half, 32768);
    assert_eq!(t::from_fixed(Fixed::ONE), 65535);
    assert_eq!(t::from_fixed(Fixed::parse(b"1.5").unwrap()), 65535);
    assert_eq!(t::from_fixed(Fixed::parse(b"-1").unwrap()), 0);
    assert_eq!(t::from_u8(128), 32896);
    assert_eq!(t::to_u8(32767), 127);
    assert_eq!(t::to_u8(16513), 64);
    assert_eq!(t::mul(65535, 1234), 1234);
    assert_eq!(t::mul(32768, 32768), 16384);
    // Multiply of gray 128 by gray 128: 32896² / 65535 = 16512.502.
    assert_eq!(t::blend_component(BlendMode::Multiply, 32896, 32896), 16513);
    // Red at half over white.
    assert_eq!(
        t::composite_over_page([65535; 3], [65535, 0, 0], half, BlendMode::Normal),
        [65535, 32767, 32767]
    );
    // Over a transparent backdrop, the blend mode does not count.
    assert_eq!(
        t::composite(
            t::Pixel::default(),
            [65535, 0, 0],
            half,
            BlendMode::Multiply
        ),
        t::Pixel {
            color: [65535, 0, 0],
            alpha: 32768
        }
    );
    // Red at half over blue at half: αr = 3/4, Cr = (2/3, 0, 1/3).
    let backdrop = t::Pixel {
        color: [0, 0, 65535],
        alpha: half,
    };
    assert_eq!(
        t::composite(backdrop, [65535, 0, 0], half, BlendMode::Normal),
        t::Pixel {
            color: [43690, 0, 21845],
            alpha: 49152
        }
    );
    // An object of full shape in a knockout group replaces what is below.
    assert_eq!(
        t::knockout(
            backdrop,
            t::Pixel::default(),
            [65535, 0, 0],
            65535,
            half,
            BlendMode::Normal
        ),
        t::Pixel {
            color: [65535, 0, 0],
            alpha: 32768
        }
    );
    // Without shape, it leaves it.
    assert_eq!(
        t::knockout(
            backdrop,
            t::Pixel::default(),
            [65535, 0, 0],
            0,
            0,
            BlendMode::Normal
        ),
        backdrop
    );
    assert_eq!(t::union(half, half), 49152);
    // 0.30 × 65535 = 19660.5, rounded to even.
    assert_eq!(t::luminosity([65535, 0, 0]), 19660);
    assert_eq!(t::luminosity([65535; 3]), 65535);
    // A black backdrop of opacity 1 removed from a group of opacity 1/2
    // whose result is gray 1/2: white.
    let initial = t::Pixel {
        color: [0; 3],
        alpha: 65535,
    };
    assert_eq!(t::remove_backdrop([32768; 3], initial, half), [65535; 3]);
    assert_eq!(
        t::blend(BlendMode::Luminosity, [65535, 0, 0], [65535; 3]),
        [65535; 3]
    );
}

/// A rational number for the reference formulas.
#[derive(Clone, Copy, Debug)]
struct Q(i128, i128);

fn gcd(a: i128, b: i128) -> i128 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

impl Q {
    fn new(n: i128, d: i128) -> Q {
        let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
        let g = gcd(n, d).max(1);
        Q(n / g, d / g)
    }

    fn int(n: i128) -> Q {
        Q(n, 1)
    }

    fn add(self, o: Q) -> Q {
        let g = gcd(self.1, o.1).max(1);
        Q::new(self.0 * (o.1 / g) + o.0 * (self.1 / g), self.1 / g * o.1)
    }

    fn sub(self, o: Q) -> Q {
        self.add(Q(-o.0, o.1))
    }

    fn mul(self, o: Q) -> Q {
        let (g1, g2) = (gcd(self.0, o.1).max(1), gcd(o.0, self.1).max(1));
        Q::new((self.0 / g1) * (o.0 / g2), (self.1 / g2) * (o.1 / g1))
    }

    fn div(self, o: Q) -> Q {
        self.mul(Q::new(o.1, o.0))
    }

    fn lt(self, o: Q) -> bool {
        self.sub(o).0 < 0
    }

    /// Whether a value of 0 to 65535 is within 1 of this one.
    fn near(self, v: u16) -> bool {
        let d = self.sub(Q::int(i128::from(v)));
        d.0.abs() <= d.1
    }
}

fn min(a: Q, b: Q) -> Q {
    if a.lt(b) { a } else { b }
}

fn max(a: Q, b: Q) -> Q {
    if a.lt(b) { b } else { a }
}

/// The separable blend modes of ISO 32000-2 11.3.5.2 on rationals of 0 to
/// 65535; the square root of SoftLight bounded in 2^−24 units.
fn reference(mode: BlendMode, b: i128, s: i128) -> Q {
    let one = Q::int(65535);
    let (b, s) = (Q::int(b), Q::int(s));
    let multiply = |b: Q, s: Q| b.mul(s).div(one);
    let screen = |b: Q, s: Q| b.add(s).sub(multiply(b, s));
    let half = Q::new(65535, 2);
    let hard = |b: Q, s: Q| {
        if !half.lt(s) {
            multiply(b, s.add(s))
        } else {
            screen(b, s.add(s).sub(one))
        }
    };
    match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => multiply(b, s),
        BlendMode::Screen => screen(b, s),
        BlendMode::Overlay => hard(s, b),
        BlendMode::Darken => min(b, s),
        BlendMode::Lighten => max(b, s),
        BlendMode::ColorDodge => {
            if b.0 == 0 {
                Q::int(0)
            } else if !s.lt(one) {
                one
            } else {
                min(one, b.mul(one).div(one.sub(s)))
            }
        }
        BlendMode::ColorBurn => {
            if !b.lt(one) {
                one
            } else if s.0 == 0 {
                Q::int(0)
            } else {
                one.sub(min(one, one.sub(b).mul(one).div(s)))
            }
        }
        BlendMode::HardLight => hard(b, s),
        BlendMode::SoftLight => {
            let x = b.div(one);
            if !half.lt(s) {
                b.sub(one.sub(s.add(s)).mul(x).mul(Q::int(1).sub(x)))
            } else {
                let d = if !Q::new(1, 4).lt(x) {
                    Q::int(16)
                        .mul(x)
                        .sub(Q::int(12))
                        .mul(x)
                        .add(Q::int(4))
                        .mul(x)
                } else {
                    let scaled = (x.0 << 48) / x.1;
                    Q::new(isqrt(scaled as u128) as i128, 1 << 24)
                };
                b.add(s.add(s).sub(one).mul(d.mul(one).sub(b)).div(one))
            }
        }
        BlendMode::Difference => max(b, s).sub(min(b, s)),
        BlendMode::Exclusion => b.add(s).sub(Q::int(2).mul(multiply(b, s))),
        _ => unreachable!(),
    }
}

const SEPARABLE: [BlendMode; 12] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
    BlendMode::SoftLight,
    BlendMode::Difference,
    BlendMode::Exclusion,
];

/// A random component, often at the ends, the middle and the quarter.
fn component(rng: &mut Lcg) -> u16 {
    match rng.next(8) {
        0 => 0,
        1 => 65535,
        2 => 32767 + rng.next(2) as u16,
        3 => 16383 + rng.next(3) as u16,
        _ => rng.next(65536) as u16,
    }
}

#[test]
fn adr0073_i4_separable_modes_match_the_rational_formulas() {
    let mut rng = Lcg(4);
    for mode in SEPARABLE {
        for _ in 0..4000 {
            let (b, s) = (component(&mut rng), component(&mut rng));
            let v = t::blend_component(mode, b, s);
            let r = reference(mode, i128::from(b), i128::from(s));
            assert!(r.near(v), "{mode:?} {b} {s}: {v} against {r:?}");
        }
    }
    // Screen and Difference by their formulas.
    assert_eq!(t::blend_component(BlendMode::Screen, 32896, 32896), 49279);
    assert_eq!(t::blend_component(BlendMode::Difference, 65535, 0), 65535);
    assert_eq!(t::blend_component(BlendMode::Difference, 1000, 3000), 2000);
}

type Color = [Q; 3];

fn lum_q(c: Color) -> Q {
    Q::new(30, 100)
        .mul(c[0])
        .add(Q::new(59, 100).mul(c[1]))
        .add(Q::new(11, 100).mul(c[2]))
}

fn least(c: Color) -> Q {
    min(min(c[0], c[1]), c[2])
}

fn most(c: Color) -> Q {
    max(max(c[0], c[1]), c[2])
}

fn clip_q(c: Color) -> Color {
    let one = Q::int(65535);
    let (l, n, x) = (lum_q(c), least(c), most(c));
    let c = if n.lt(Q::int(0)) {
        c.map(|v| l.add(v.sub(l).mul(l).div(l.sub(n))))
    } else {
        c
    };
    if one.lt(x) {
        c.map(|v| l.add(v.sub(l).mul(one.sub(l)).div(x.sub(l))))
    } else {
        c
    }
}

fn set_lum_q(c: Color, l: Q) -> Color {
    let d = l.sub(lum_q(c));
    clip_q(c.map(|v| v.add(d)))
}

fn sat_q(c: Color) -> Q {
    most(c).sub(least(c))
}

fn set_sat_q(c: Color, s: Q) -> Color {
    let mut order = [0, 1, 2];
    order.sort_by(|&i, &j| {
        if c[i].lt(c[j]) {
            std::cmp::Ordering::Less
        } else if c[j].lt(c[i]) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let [lo, mid, hi] = order;
    let mut out = [Q::int(0); 3];
    if c[lo].lt(c[hi]) {
        out[mid] = c[mid].sub(c[lo]).mul(s).div(c[hi].sub(c[lo]));
        out[hi] = s;
    }
    out
}

#[test]
fn adr0073_i8_non_separable_modes_match_the_rational_formulas() {
    let mut rng = Lcg(8);
    let modes = [
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];
    for mode in modes {
        for _ in 0..3000 {
            let b = [0; 3].map(|_| component(&mut rng));
            let s = [0; 3].map(|_| component(&mut rng));
            let (qb, qs) = (
                b.map(|v| Q::int(i128::from(v))),
                s.map(|v| Q::int(i128::from(v))),
            );
            let r = match mode {
                BlendMode::Hue => set_lum_q(set_sat_q(qs, sat_q(qb)), lum_q(qb)),
                BlendMode::Saturation => set_lum_q(set_sat_q(qb, sat_q(qs)), lum_q(qb)),
                BlendMode::Color => set_lum_q(qs, lum_q(qb)),
                _ => set_lum_q(qb, lum_q(qs)),
            };
            let v = t::blend(mode, b, s);
            for i in 0..3 {
                assert!(r[i].near(v[i]), "{mode:?} {b:?} {s:?}: {v:?} against {r:?}");
            }
        }
    }
}
