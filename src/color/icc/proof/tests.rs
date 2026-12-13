use super::*;
use crate::fixed::Fixed;

const UNIT: i64 = Fixed::ONE.raw();

#[test]
fn adr0086_i7_simplex_all_axis_orders() {
    let samples: Vec<u16> = (0..16).map(|corner| (corner * corner + 1) * 257).collect();
    let fractions = [UNIT / 8, UNIT * 3 / 8, UNIT * 5 / 8, UNIT * 7 / 8];
    for a in 0..4 {
        for b in (0..4).filter(|&b| b != a) {
            for c in (0..4).filter(|&c| c != a && c != b) {
                let d = 6 - a - b - c;
                let mut coordinates = [Fixed::ZERO; 4];
                for (axis, fraction) in [a, b, c, d].into_iter().zip(fractions) {
                    coordinates[axis] = Fixed::from_raw(fraction);
                }
                let bit = |axis: usize| 1 << (3 - axis);
                let corners = [0, bit(d), bit(d) | bit(c), 15 - bit(a), 15];
                let weighted: u64 = corners
                    .into_iter()
                    .zip([1, 2, 2, 2, 1])
                    .map(|(corner, weight)| u64::from(samples[corner]) * weight)
                    .sum();
                let expected = (weighted * (UNIT as u64 / 8) + 32767) / 65535;
                let actual = simplex::<1>(&[2; 4], &samples, &coordinates).unwrap();
                assert_eq!(actual[0].raw(), expected as i64, "{:?}", [a, b, c, d]);
            }
        }
    }
}

#[test]
fn adr0086_i7_simplex_ties_endpoints_and_adjacent_fractions() {
    let mut samples = vec![u16::MAX; 16];
    samples[0] = 0;
    samples[15] = 32768;
    let eval = |input: [Fixed; 4]| simplex::<1>(&[2; 4], &samples, &input).unwrap()[0].raw();
    assert_eq!(eval([Fixed::ZERO; 4]), 0);
    assert_eq!(eval([Fixed::ONE; 4]), (32768 * UNIT + 32767) / 65535);
    let half = Fixed::from_raw(UNIT / 2);
    assert_eq!(eval([half; 4]), (32768 * (UNIT / 2) + 32767) / 65535);
    assert_eq!(
        eval([half, half, half, Fixed::from_raw(half.raw() + 1)]),
        (32768 * (UNIT / 2 - 1) + 65535 + 32767) / 65535
    );
}

fn fixture_lut(forward: bool) -> Vec<u8> {
    let (input, output) = if forward { (4, 3) } else { (3, 4) };
    let mut tag = vec![0; 52];
    tag[..4].copy_from_slice(b"mft2");
    tag[8..11].copy_from_slice(&[input, output, 2]);
    for at in [12, 28, 44] {
        tag[at..at + 4].copy_from_slice(&65536u32.to_be_bytes());
    }
    tag[48..52].copy_from_slice(&[0, 2, 0, 2]);
    for _ in 0..input {
        tag.extend([0, 0, 255, 255]);
    }
    for vertex in 0..(1 << input) {
        for channel in 0..output {
            let high = vertex & (1 << (input - 1 - channel % input)) != 0;
            tag.extend(if high { [255, 255] } else { [0, 0] });
        }
    }
    for _ in 0..output {
        tag.extend([0, 0, 255, 255]);
    }
    tag
}

pub(crate) fn fixture_profile() -> Vec<u8> {
    let tags = [
        (b"A2B1", fixture_lut(true)),
        (b"B2A1", fixture_lut(false)),
        (
            b"wtpt",
            b"XYZ \0\0\0\0\0\0\xf0\0\0\x01\0\0\0\0\xc0\0".to_vec(),
        ),
    ];
    let mut profile = vec![0; 132 + tags.len() * 12];
    profile[8] = 4;
    profile[12..24].copy_from_slice(b"prtrCMYKXYZ ");
    profile[36..40].copy_from_slice(b"acsp");
    profile[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    for (i, (signature, tag)) in tags.into_iter().enumerate() {
        let at = 132 + i * 12;
        let offset = profile.len() as u32;
        profile[at..at + 4].copy_from_slice(signature);
        profile[at + 4..at + 8].copy_from_slice(&offset.to_be_bytes());
        profile[at + 8..at + 12].copy_from_slice(&(tag.len() as u32).to_be_bytes());
        profile.extend(tag);
        profile.resize(profile.len().next_multiple_of(4), 0);
    }
    let size = profile.len() as u32;
    profile[..4].copy_from_slice(&size.to_be_bytes());
    profile
}

#[test]
fn adr0086_i7_xyz_uses_both_relative_transforms() {
    let bytes = fixture_profile();
    let profile = ProofProfile::parse(&bytes).unwrap();
    let white = [
        Fixed::from_raw(0xf000 << 16),
        Fixed::ONE,
        Fixed::from_raw(0xc000 << 16),
    ];
    assert_eq!(profile.media_white, Some(white));
    let color = [1000, 21000, 44000, 65535];
    let xyz = profile.cmyk_to_xyz(color).unwrap();
    for (actual, sample) in xyz.into_iter().zip([1000, 21000, 44000]) {
        assert!(actual.raw().abs_diff(i64::from(sample) << 17) <= 1);
    }
    assert_eq!(
        profile.xyz_to_cmyk(xyz).unwrap(),
        [1000, 21000, 44000, 1000]
    );
    assert_eq!(profile.cmyk_to_xyz([0; 4]).unwrap(), D50);
}

#[test]
fn adr0086_i6_malformed_output_profiles_are_rejected() {
    let valid = fixture_profile();
    for (offset, replacement) in [
        (0, b"\0\0\0\0" as &[u8]),
        (12, b"mntr"),
        (36, b"----"),
        (144, b"A2B1"),
        (148, b"\0\0\0\x01"),
        (148, b"\0\0\0\xac"),
    ] {
        let mut changed = valid.clone();
        changed[offset..offset + replacement.len()].copy_from_slice(replacement);
        assert!(ProofProfile::parse(&changed).is_err(), "offset {offset}");
    }
}

#[test]
fn adr0086_i7_lookup_tables_have_the_specified_axes_and_samples() {
    let profile = ProofProfile::parse(&fixture_profile()).unwrap();
    let forward = profile.lookup_table(ProofDirection::CmykToXyz).unwrap();
    assert_eq!(forward.version, 1);
    assert_eq!(forward.profile_sha256, profile.sha256);
    assert_eq!(forward.axes, b"CMYK");
    assert_eq!(forward.points, [17; 4]);
    assert_eq!(forward.sample, ProofSample::SignedQ32_32);
    assert_eq!(forward.bytes.len(), 17usize.pow(4) * 3 * 8);
    // Ignore the all-zero ink special case. Vary K then Y.
    assert_eq!(&forward.bytes[24..48], &[0; 24]);
    assert_ne!(&forward.bytes[17 * 24..18 * 24], &[0; 24]);

    let reverse = profile.lookup_table(ProofDirection::XyzToCmyk).unwrap();
    assert_eq!(reverse.axes, b"XYZ");
    assert_eq!(reverse.points, [33; 3]);
    assert_eq!(reverse.sample, ProofSample::Unsigned16);
    assert_eq!(reverse.bytes.len(), 33usize.pow(3) * 4 * 2);
    assert_eq!(&reverse.bytes[reverse.bytes.len() - 8..], &[255; 8]);
}

#[test]
fn adr0086_i7_fractional_curve_powers_round_exact_midpoints_to_even() {
    let gamma = Fixed::from_raw(3i64 << 31);
    let curve = Curve::new(super::super::Shape::Power(gamma)).unwrap();
    for (odd_root, expected) in [(1i64, 0), (3, 14), (5, 62), (7, 172)] {
        // x = (odd_root / 2^11)^2; x^(3/2) × 2^32 = odd_root^3 / 2.
        let x = Fixed::from_raw((odd_root * odd_root) << 10);
        let mut value = [x];
        evaluate_curves(std::slice::from_ref(&curve), &mut value).unwrap();
        assert_eq!(value[0].raw(), expected, "root {odd_root}");
    }
}

#[test]
fn adr0086_i7_fractional_powers_distinguish_both_sides_of_a_midpoint() {
    for (root, expected) in [(3i64, [13, 14, 14]), (5, [62, 62, 63])] {
        let midpoint = (root * root) << 10;
        for (delta, expected) in [-1, 0, 1].into_iter().zip(expected) {
            let actual = rational_power(Fixed::from_raw(midpoint + delta), 3, 2).unwrap();
            assert_eq!(actual.raw(), expected);
        }
    }
    for raw in [1, 5, 65535, 1 << 31, (1i64 << 32) + 5, i64::MAX] {
        let n = (raw as u128) << 32;
        let low = n.isqrt();
        let next = u128::from(4 * n > (2 * low + 1).pow(2));
        assert_eq!(
            rational_power(Fixed::from_raw(raw), 1, 2).unwrap().raw(),
            (low + next) as i64,
        );
    }
    assert_eq!(
        rational_power(Fixed::from_int(-8).unwrap(), 1, 3).unwrap(),
        Fixed::from_int(-2).unwrap()
    );
    assert!(rational_power(Fixed::from_int(-8).unwrap(), 1, 2).is_err());
    assert!(rational_power(Fixed::ZERO, -1, 3).is_err());
    assert!(rational_power(Fixed::from_int(2).unwrap(), 64, 1).is_err());
}
