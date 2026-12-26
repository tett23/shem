use super::*;
use crate::color::adr0066_tests::*;
use crate::content::RenderingIntent;
use crate::pdf::Document;

/// A deterministic sequence of numbers.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 20
}

const RENDERINGS: [(RenderingIntent, bool); 4] = [
    (RenderingIntent::RelativeColorimetric, false),
    (RenderingIntent::RelativeColorimetric, true),
    (RenderingIntent::Perceptual, true),
    (RenderingIntent::AbsoluteColorimetric, false),
];

/// Checks ranges of every size of the components: each color is within the
/// bounds of its ranges.
fn holds(what: &str, space: &ColorSpace) {
    let mut state = 66;
    for (intent, black_point) in RENDERINGS {
        let rendering = Rendering {
            intent,
            black_point,
        };
        for trial in 0..150 {
            let ranges: Vec<(i64, i64)> = (0..space.components())
                .map(|_| {
                    let lo = (next(&mut state) % (1 << 32)) as i64;
                    let width = (next(&mut state) % (1 << 32)) as i64 >> (trial % 32);
                    (lo - (1 << 28), width)
                })
                .collect();
            let values: Vec<Bounds> = ranges
                .iter()
                .map(|&(lo, width)| Bounds::new(Fixed::from_raw(lo), Fixed::from_raw(lo + width)))
                .collect();
            let bounds = space.rgb_bounds(&values, rendering).unwrap();
            for k in 0..12 {
                let at: Vec<Fixed> = ranges
                    .iter()
                    .map(|&(lo, width)| match k {
                        0 => lo,
                        1 => lo + width,
                        _ => lo + next(&mut state) as i64 % (width + 1),
                    })
                    .map(Fixed::from_raw)
                    .collect();
                let rgb = space.rgb_with(&at, rendering).unwrap();
                for (channel, v) in rgb.into_iter().enumerate() {
                    assert!(
                        (bounds.lo[channel]..=bounds.hi[channel]).contains(&v),
                        "{what} {rendering:?} {at:?} in {ranges:?}: {rgb:?} {bounds:?}"
                    );
                }
            }
        }
    }
}

/// A CLUT of random values, in the 16-bit encoding of any PCS.
fn random_clut(inputs: u32, grid: usize) -> Vec<u16> {
    let mut state = 99;
    (0..grid.pow(inputs) * 3)
        .map(|_| next(&mut state) as u16)
        .collect()
}

fn profiles() -> Vec<(&'static str, Vec<u8>, usize)> {
    let lut = |space: &[u8; 4], pcs: &[u8; 4], tag: Vec<u8>| {
        profile(
            b"prtr",
            space,
            pcs,
            4,
            &[(b"wtpt", xyz([0xe000, 0xf000, 0xc000])), (b"A2B0", tag)],
        )
    };
    let bent: Vec<u16> = vec![0, 9000, 3000, 65535, 40000];
    vec![
        ("sRGB of version 2", srgb_v2(), 3),
        ("sRGB of version 4", srgb_v4(), 3),
        ("RGB of a gamma", rgb_profile(4, curv_gamma(563)), 3),
        ("RGB of a bent table", rgb_profile(4, curv(&bent)), 3),
        ("para 0", rgb_profile(4, para(0, &[0x1cccc])), 3),
        (
            "para 1",
            rgb_profile(4, para(1, &[0x20000, 0x12000, -0x2000])),
            3,
        ),
        (
            "para 2",
            rgb_profile(4, para(2, &[0x18000, 0xe000, -0x1000, 0x800])),
            3,
        ),
        (
            "para 4",
            rgb_profile(
                4,
                para(4, &[0x26666, 0xf2a7, 0x0d59, 0x13d0, 0x0a5b, 0x40, 0x80]),
            ),
            3,
        ),
        (
            "falling para 3",
            rgb_profile(4, para(3, &[0x20000, -0x10000, 0x10000, 0x8000, 0x4000])),
            3,
        ),
        ("gray", gray_profile(curv_gamma(461)), 1),
        (
            "gray of Lab",
            profile(
                b"mntr",
                b"GRAY",
                b"Lab ",
                4,
                &[(b"wtpt", xyz(D50)), (b"kTRC", curv_gamma(256))],
            ),
            1,
        ),
        (
            "CMYK to XYZ",
            lut(b"CMYK", b"XYZ ", lut16(4, 3, &random_clut(4, 3))),
            4,
        ),
        (
            "CMYK to legacy Lab",
            lut(b"CMYK", b"Lab ", lut16(4, 3, &random_clut(4, 3))),
            4,
        ),
        (
            "CMYK to Lab",
            lut(b"CMYK", b"Lab ", lut_atob(4, 3, &random_clut(4, 3))),
            4,
        ),
        (
            "RGB to Lab",
            lut(b"RGB ", b"Lab ", lut_atob(3, 4, &random_clut(3, 4))),
            3,
        ),
    ]
}

#[test]
fn adr0143_i2_the_colors_are_within_the_bounds() {
    for device in [Device::Gray, Device::Rgb, Device::Cmyk] {
        holds("device", &ColorSpace::Device(device));
    }
    for (what, profile, n) in profiles() {
        let (_doc, space) = space_of(&profile, &format!("/N {n}"));
        assert!(matches!(space, ColorSpace::Icc(_)), "{what}");
        holds(what, &space);
    }
}

fn parsed(space: &str) -> ColorSpace {
    let doc =
        Document::parse(&crate::pdf::tests::build_pdf(&["<< /Type /Catalog >>"], "")).unwrap();
    ColorSpace::load(
        &doc,
        &crate::pdf::parse_object_bytes(space.as_bytes()).unwrap(),
    )
    .unwrap()
}

const TINT: &str =
    "/DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [.1 1 .7 .2] /N 1.3 >>";

#[test]
fn the_colors_of_a_tint_are_within_the_bounds() {
    holds("spot", &parsed(&format!("[/Separation /Spot {TINT}]")));
    holds("All", &parsed(&format!("[/Separation /All {TINT}]")));
}

#[test]
fn a_space_without_a_proof_has_no_bounds() {
    let lab = parsed("[/Lab << /WhitePoint [.9505 1 1.089] >>]");
    assert_eq!(lab.rgb_bounds(&[Bounds::UNIT; 3], Rendering::DEFAULT), None);
    // The error of a power above 2 is not bounded.
    let (_doc, steep) = space_of(&rgb_profile(4, para(1, &[0x20000, 0x40000, 0])), "/N 3");
    assert_eq!(
        steep.rgb_bounds(&[Bounds::UNIT; 3], Rendering::DEFAULT),
        None
    );
}

/// The proof is worth its cost: most of the 2^16 cells of a ramp across the
/// whole range of a space have one color.
#[test]
fn most_cells_of_a_ramp_have_one_color() {
    for (what, profile, n) in [
        ("sRGB of version 2", srgb_v2(), 3),
        ("sRGB of version 4", srgb_v4(), 3),
        ("gray", gray_profile(curv_gamma(461)), 1),
    ] {
        let (_doc, space) = space_of(&profile, &format!("/N {n}"));
        let proven = (0..1 << 16)
            .step_by(61)
            .filter(|&k: &i64| {
                let cell =
                    Bounds::new(Fixed::from_raw(k << 16), Fixed::from_raw((k << 16) + 65535));
                space
                    .rgb_bounds(&vec![cell; n], Rendering::DEFAULT)
                    .and_then(RgbBounds::constant)
                    .is_some()
            })
            .count();
        let cells = (1usize << 16).div_ceil(61);
        assert!(proven * 100 >= cells * 95, "{what}: {proven} of {cells}");
    }
}
